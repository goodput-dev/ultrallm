# Guardrails

Guardrails check request and response text, and can block it, mask it or log a verdict.
They use LiteLLM's configuration format: a top-level `guardrails:` list.
**Nothing runs unless you configure it.** A proxy with no `guardrails:` section forwards
requests unchanged.

## Configuration

```yaml
guardrails:
  - guardrail_name: mask-pii             # the name requests and /guardrails/list use
    litellm_params:
      guardrail: ultrallm_pii            # the type, see below
      mode: pre_call                     # or a list: [pre_call, post_call]
      default_on: true                   # run on every request

  - guardrail_name: injection
    litellm_params:
      guardrail: lakera_v2
      mode: during_call
      api_key: os.environ/LAKERA_API_KEY
      default_on: false                  # runs only when a request asks for it
```

These keys apply to every guardrail:

| Key | Meaning |
|-----|---------|
| `guardrail` | Type (required). See [Types](#types). An unsupported type is a startup error. |
| `mode` | `pre_call`, `during_call`, `post_call`, `logging_only`, or a list of them. Default `pre_call`. |
| `default_on` | `true`: runs on every request. `false` (default): runs only when the request names it. |
| `action` | `block`, `mask` or `log`. The default is `mask` for `ultrallm_pii` and `presidio`, and `block` for everything else. `mask` is only accepted for types that can mask, and not with `during_call`. |
| `priority` | Integer. Higher runs first. Ties run in config order. |
| `fail_open` | `true`: if the vendor API fails, let the request through and log a warning. Default `false`: the request fails with 503. |
| `timeout_ms` | Vendor call timeout. Default 10000. |
| `guardrail_info` | Free-form data that `GET /guardrails/list` returns. |

Configuration errors stop the server at startup rather than leaving a guardrail silently
off. These are errors: an unknown type, a missing credential, a bad regex, an
unsupported JSON Schema keyword, `mask` with `during_call`, or a duplicate name.

### Choosing guardrails per request

A request can turn on `default_on: false` guardrails by name, the same way LiteLLM does:

```json
{"model": "gpt-4o", "messages": [...], "guardrails": ["injection"]}
{"model": "gpt-4o", "messages": [...], "metadata": {"guardrails": ["injection"]}}
```

The `guardrails` field is not forwarded to the provider. Naming a guardrail that is not
configured returns 400 (`invalid_guardrail`). A request cannot turn off a
`default_on: true` guardrail.

## Modes and where they run

| Mode | What it does | Chat (non-streaming) | Chat (streaming) | `/v1/completions` |
|------|--------------|:---:|:---:|:---:|
| `pre_call` | Checks the input before the provider call. It can block, or mask the text that is sent upstream. | yes | yes | yes |
| `during_call` | Checks the input in parallel with the provider call. If it trips, the provider response is discarded and the request fails. It can only block. | yes | yes (checked before the first byte is streamed) | yes |
| `post_call` | Checks the generated text. It can block, or mask the returned text. | yes | **no** (not supported on streaming responses) | yes |
| `logging_only` | Checks the input and the output in the background after the response. It never blocks. The verdict is logged (`tracing`, `warn` when it would flag). | yes | input only | yes |

`/v1/responses` and `/v1/messages` are translated to chat completions and run the same
guardrails, with the per-request selection read from their own body. Non-streaming
requests behave like non-streaming chat. Streaming requests run `pre_call` only.

Text is taken from string `content` and from `text`/`input_text` parts of multi-part
`content` arrays. Images, audio and files are not checked. Masking rewrites those text
parts in place, so the masked text is what the provider receives. Each guardrail sees
all of a request's text segments joined with newlines.

A cached response (cache hit) is returned without `post_call` checks. `pre_call` still
runs, so the cache key uses the masked input.

### Errors

Blocked requests return HTTP 400 with an OpenAI-shaped error that names the guardrail:

```json
{"error": {"message": "Violated guardrail policy 'injection': Potential prompt injection detected",
           "type": "invalid_request_error", "param": null, "code": "guardrail_violation"}}
```

A vendor that cannot be reached returns 503 (`guardrail_unavailable`) unless the
guardrail sets `fail_open: true`. On the streaming and `/v1/completions` paths the error
also carries `"guardrail": "<name>"`. On the non-streaming chat path the `code` is
upper-case (`GUARDRAIL_VIOLATION`), like that path's other errors.

## Types

### Built-in (no external service)

| `guardrail` | Checks | Can mask | Parameters |
|-------------|--------|:---:|-----------|
| `ultrallm_pii` | Regex PII: `EMAIL_ADDRESS`, `PHONE_NUMBER` (North American, with separators), `US_SSN`, `CREDIT_CARD` (13-19 digits, Luhn-checked), `IP_ADDRESS` (IPv4). Masking writes `<ENTITY>`. It is pattern matching, not NER, so it finds no names or addresses (use `presidio` for those). | yes | `entities: [EMAIL_ADDRESS, ...]` (default: all) |
| `ultrallm_prompt_injection` | Word-bounded phrase patterns for textbook injections: "ignore/disregard previous instructions", "forget everything you were told", "reveal your system prompt", "DAN mode", "enable developer mode", "you are now an unrestricted AI", "pretend you have no restrictions", fake system delimiters. It is a heuristic that misses paraphrases. Ordinary prompts such as "guidance", "abundant" and "act as a translator" pass (regression-tested). | no | none |
| `ultrallm_max_length` | Total characters of the checked text. | no | `max_chars` (required) |
| `ultrallm_regex` | Your patterns. Masking writes `<NAME>`. | yes | `patterns`: a list of `{name, pattern}`, `[name, pattern]` or bare strings |
| `ultrallm_json_schema` | That the text (a surrounding Markdown code fence is stripped) is JSON valid against `schema`. Meant for `post_call`. It supports a subset of JSON Schema: `type`, `properties`, `required`, `additionalProperties`, `items`, `enum`, `const`, `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`, `minItems`, `maxItems`, and the annotation keywords. Any other keyword (`$ref`, `oneOf`, `format`, ...) is a config error. | no | `schema` (required) |

### Vendors

| `guardrail` | API called | Credentials and parameters |
|-------------|-----------|----------------------------|
| `presidio` | `POST {analyzer}/analyze` `{text, language, entities?, score_threshold?}`. To mask, the same analysis, then `POST {anonymizer}/anonymize` `{text, analyzer_results}`. Presidio replaces each entity with `<ENTITY_TYPE>`. | `presidio_analyzer_api_base` (or `api_base`, or `PRESIDIO_ANALYZER_API_BASE`), `presidio_anonymizer_api_base` (or `PRESIDIO_ANONYMIZER_API_BASE`; defaults to the analyzer base), `presidio_language` (default `en`), `presidio_score_thresholds: {ALL: 0.5}` or `threshold`, and `pii_entities_config: {CREDIT_CARD: BLOCK, PERSON: MASK}`. A `BLOCK` entity blocks the request. When the config is set, only its entities are analysed. |
| `lakera_v2` (alias `lakera`) | `POST {api_base}/v2/guard` (default `https://api.lakera.ai`), `Authorization: Bearer`, `{messages: [{role, content}], breakdown: true, project_id?}`. The response's `flagged` decides. Detectors with `detected: true` are reported. | `api_key` (or `LAKERA_API_KEY`), `api_base`, `project_id`. The checked text is sent as one message (`user` for input, `assistant` for output), not as the original message list. |
| `openai_moderation` | `POST {api_base}/moderations` (default `https://api.openai.com/v1`), `Authorization: Bearer`, `{model, input}`. | `api_key` (or `OPENAI_API_KEY`), `api_base`, `model` (default `omni-moderation-latest`), `categories` (only these count), `threshold` (when set, a category score at or above it counts, instead of `flagged`). |
| `azure/text_moderations` (alias `azure_content_safety`) | `POST {api_base}/contentsafety/text:analyze?api-version=2024-09-01`, `Ocp-Apim-Subscription-Key`, `{text, outputType: FourSeverityLevels, categories?}`. Text longer than 10,000 characters is sent in chunks. | `api_key` (or `AZURE_CONTENT_SAFETY_API_KEY`), `api_base` (the resource endpoint, required), `api_version`, `categories`, `severity_threshold` (default 2). |

Each vendor integration is tested against a mock of the vendor's documented request and
response format (`tests/guardrail_vendors_test.rs`). None has been run against the live
service in CI.

**Not supported yet:** Bedrock Guardrails, Aporia, Guardrails AI, Lakera v1, Azure Prompt
Shield, Google Model Armor, Pangea, Lasso, Noma, PANW Prisma AIRS, Pillar, Zscaler,
`hide_secrets`, LLM-as-judge guardrails, custom guardrail classes, the generic guardrail
API, and per-key or per-team guardrail assignment. Configuring one of these types is a
startup error.

## `GET /guardrails/list`

Any valid credential may call it. It returns the configured guardrails in LiteLLM's
shape, with no credentials:

```json
{"guardrails": [
  {"guardrail_name": "mask-pii",
   "litellm_params": {"guardrail": "ultrallm_pii", "mode": ["pre_call"], "default_on": true, "action": "mask"},
   "guardrail_info": null}
]}
```

## `/v1/moderations`

`POST /v1/moderations` runs every configured guardrail's check (whatever its mode or
`default_on`) on each input, and maps the detections to OpenAI moderation categories. With
no guardrails configured, nothing is flagged. It does not call a provider's moderation
model.

## Tests

- `src/proxy/guardrails/**`: unit tests for each built-in (including the issue #15
  false-positive prompts), text extraction from multi-part content, selection, priority,
  masking, `during_call`, and config validation.
- `tests/guardrail_vendors_test.rs`: Presidio, Lakera v2, OpenAI moderation and Azure
  against wiremock.
- `tests/guardrails_e2e_test.rs`: the real server with a mock upstream. It covers masking
  that changes the upstream request, blocking on the pipeline, streaming and
  `/v1/completions` paths, `during_call`, `post_call`, per-request selection and
  `/guardrails/list`.
