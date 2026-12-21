# Control mapping

This page maps questions from security questionnaires to the docs and code that answer them. Each row says where the answer is and whether ultrallm covers it today. Gaps are marked as gaps and link their issue where one exists.

Only the AI-CAIQ column set is here so far. SOC 2 and ISO 27001 column sets are planned under [#90](https://github.com/goodput-dev/ultrallm/issues/90) and can sit beside it as further sections.

Status values:

- **covered**: ultrallm does it today, as described in the linked doc.
- **partial**: ultrallm does part of it; the row says which part is missing.
- **known gap**: ultrallm does not do it yet.
- **customer responsibility**: the answer depends on how the operator deploys ultrallm or on their own agreements, not on ultrallm.

## AI-CAIQ

The IDs come from the Cloud Security Alliance's AI-CAIQ. The second column is our own short wording, not CSA's, so check the questionnaire itself for the exact text. Use the ID to find it.

| AI-CAIQ ID | What the reviewer asks | Where this repo answers it | Status |
|---|---|---|---|
| LOG-15.1 | Does the product record what goes into the model, both the text and its metadata, so use can be audited later? | The audit chain ([AUDIT_LINEAGE.md](AUDIT_LINEAGE.md)) records ids, model, provider, endpoint, status, token counts and cost, but no prompt text. It covers successful non-streaming `/v1/chat/completions` only: streaming chat, embeddings, other endpoints, and failed or blocked requests are not recorded ("Scope today"; [#19](https://github.com/goodput-dev/ultrallm/issues/19)). The database request logs keep message content, but streamed and failed requests are not written yet ([#59](https://github.com/goodput-dev/ultrallm/issues/59)). | known gap |
| LOG-16.1 | The same for what comes out of the model. | Same limits as LOG-15.1. The audit chain stores output token counts, not output text. Request logs store the response body for the requests they cover ([#59](https://github.com/goodput-dev/ultrallm/issues/59)). | known gap |
| LOG-08.1 | Can the customer keep sensitive data out of logs? | `litellm_settings.turn_off_message_logging` replaces message and response content in database request logs and drops it from the `litellm_settings` callbacks ([TELEMETRY.md](TELEMETRY.md#privacy-settings)). Every handler stores request logs through `AppState::record_request_log` (`src/proxy/server/mod.rs`), which applies the setting before a row is written, so chat (streaming and not), `/v1/completions`, `/v1/embeddings` and `/v1/rerank` keep only placeholders and metadata (model, status, tokens, cost, latency). `tests/message_logging_test.rs` checks each endpoint. Rows written before the setting was turned on keep their content. The older `callbacks:` integrations still send content. Fields whose names look like credentials are redacted before a log row is stored (`src/proxy/utils/redact.rs`). | partial |
| TVM-13.1 | Does the product put guardrails on model input and output? | [GUARDRAILS.md](GUARDRAILS.md): built-in PII, prompt-injection, length, regex and JSON Schema checks, plus Presidio, Lakera, OpenAI moderation and Azure Content Safety, in `pre_call`, `during_call`, `post_call` and `logging_only` modes. Nothing runs unless configured. `post_call` does not run on streaming responses or cache hits. Images, audio and files are not checked, and guardrails cannot be assigned per key or team yet ([#43](https://github.com/goodput-dev/ultrallm/issues/43)). | partial |
| STA-08.1 | Which outside suppliers does the service rely on, and is that list kept? | The upstream model providers are the ones the operator lists in `model_list`; [PROVIDERS.md](PROVIDERS.md) shows how each supported provider is reached. Guardrail vendors, callbacks, cache backends and secret managers are opt-in. [AIRGAP.md](AIRGAP.md) lists which outbound settings `--offline` checks and which it does not. | customer responsibility |
| STA-09.1 | Does the product ship a bill of materials for what it is built from? | Each release publishes a CycloneDX SBOM of the source tree, signed with cosign ([PROVENANCE.md](PROVENANCE.md)). `cargo deny` checks dependency advisories, licences, bans and sources in CI ([COMPLIANCE_OSSF.md](COMPLIANCE_OSSF.md)). The SBOM covers ultrallm's code, not the model providers a deployment calls (see STA-08.1). | covered |
| DSP-05.1 | Is there a document that shows where data goes and where it is kept? | There is no single data-flow page yet; the threat model planned in [#90](https://github.com/goodput-dev/ultrallm/issues/90) adds the diagram. For now the flows are spread over [PROVIDERS.md](PROVIDERS.md) (upstream calls), [CACHING.md](CACHING.md) (cache stores), [TELEMETRY.md](TELEMETRY.md) (request logs, metrics, callbacks), [GUARDRAILS.md](GUARDRAILS.md) (guardrail vendors) and [AUDIT_LINEAGE.md](AUDIT_LINEAGE.md) (audit table). | partial |
| DSP-16.1 (ultrallm) | How long does ultrallm keep the data it stores, and how is it deleted? | See [What ultrallm stores](#what-ultrallm-stores). Cache entries expire by TTL. Request logs are deleted after `general_settings.maximum_spend_logs_retention_period` when it is set (unset by default). The audit table has no retention job, so its rows stay until the operator deletes them. | partial |
| DSP-16.1 (upstream provider) | The same for what the model provider keeps after a call. | Set by the customer's own agreement with each provider. ultrallm forwards the request and has no say in it. | customer responsibility |

Why two rows for DSP-16.1? The answers come from different places. The first is about what ultrallm writes to stores you run: the cache and the request-log and audit tables in the gateway's database. The second is about what a model provider keeps once it has the request. That is set by your agreement with the provider, for example its retention terms, and ultrallm can't change it.

### What ultrallm stores

| Store | What it holds | How long | Settings |
|---|---|---|---|
| Response cache, `local` / `memory` | Chat completion responses | Entry TTL, default 300 s; at most `max_entries` (default 1,000); lost on restart | `ttl` / `default_ttl`; per request `ttl`, `no-store` ([CACHING.md](CACHING.md#per-request-controls)) |
| Response cache, `redis` | Chat completion responses | Redis TTL (`SET ... EX ttl`) | as above |
| Response cache, `disk` | JSON files under `disk_cache_dir` (default `/tmp/ultrallm_cache`) | TTL; an hourly task removes expired files | as above |
| Response cache, `s3` | One JSON object per entry | TTL is checked on read, and an expired object is deleted only when read; a bucket lifecycle rule has to remove the rest | as above |
| Semantic cache, `redis-semantic` / `qdrant-semantic` | Prompt text, its embedding and the response (`src/proxy/cache/redis_semantic.rs:207`, `src/proxy/cache/qdrant.rs:219`) | Redis: Redis TTL. Qdrant: expired points are skipped on search but stay in the collection until overwritten | as above |
| Request logs (`request_logs` table) | Request text and response body, ids, model, tokens, cost, latency | Kept until deleted by default. Set `general_settings.maximum_spend_logs_retention_period` (for example `30d`) to delete older rows at startup and then every `maximum_spend_logs_retention_interval` (default `1d`); see `src/proxy/database/retention.rs` | `turn_off_message_logging` (all LLM endpoints; see LOG-08.1) |
| Audit table (`audit_lineage`, enterprise build) | Metadata only (see LOG-15.1) | No retention job. `security.audit.retention_days` is parsed but not used ([AUDIT_LINEAGE.md](AUDIT_LINEAGE.md#enabling-it)) | none today |
| Callbacks | Langfuse receives input and output. `otel` and `lmstore` spans carry no content. The older `callbacks:` integrations include content ([TELEMETRY.md](TELEMETRY.md#privacy-settings)) | Kept by the destination, under the operator's own setup | `turn_off_message_logging`, `redact_user_api_key_info` |

Any caller can set its own cache `ttl` or `no-store` on a request, because per-key `allowed_cache_controls` is not supported ([CACHING.md](CACHING.md#per-request-controls)).
