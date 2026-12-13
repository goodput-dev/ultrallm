# Guardrails

UltraLLM ships a small guardrail framework (`src/proxy/guardrails/`) that checks request
text before it is sent to a provider. This page describes what the running server actually
does today.

## What runs in the server

At startup the server builds a fixed guardrail set with `GuardrailManager::with_defaults()`
(`src/proxy/server/init.rs`). It is always on and is **not configurable**: the top-level
`guardrails:` key in the config file is parsed but never read (see
[Configuration](#configuration) below).

The default set contains four **input** guardrails, all with action `Block`:

| Name | Detects |
|------|---------|
| `builtin_pii` | US SSNs (`123-45-6789`), Visa/MasterCard/Amex/Discover numbers, email addresses, US-format phone numbers, IPv4 addresses (regex based) |
| `builtin_prompt_injection` | Regex patterns ("ignore previous instructions", "reveal your system prompt", "you are now a ...", "DAN/jailbreak/bypass/override", "pretend you are", "developer/admin mode", fenced role delimiters) and keywords ("disregard", "act as", "simulate", "hypothetically", "in theory", "for educational purposes", ...) |
| `builtin_toxicity` | Three threat/harassment regexes (e.g. "kill all ...", "I'm going to hurt", "you should die") |
| `builtin_max_length` | Input longer than 100,000 characters |

There are no default **output** guardrails, so the output check is currently a no-op.

### Where guardrails apply

- `POST /v1/chat/completions` (streaming and non-streaming): the text content of every
  message is joined and checked before the cache lookup and provider call. Only messages
  whose `content` is a plain string are checked; array (multi-part) content is skipped.
- `POST /v1/responses` and `POST /v1/messages`: translated to chat completions first, then
  checked exactly like `/v1/chat/completions` (input checks always, output checks on
  non-streaming requests). Blocks are reported in each API's own error shape.
- `POST /v1/moderations`: each input is run through the same guardrails and the detections
  are mapped onto OpenAI moderation categories.

Other endpoints (`/v1/completions`, embeddings, pass-through routes, etc.) are not checked.

### Blocked requests

A blocked request returns HTTP 400 in the OpenAI error format:

```json
{
  "error": {
    "message": "Content blocked by: builtin_pii",
    "type": "invalid_request_error",
    "param": null,
    "code": "CONTENT_POLICY_VIOLATION"
  }
}
```

If an output guardrail were to block, the response would be HTTP 500 with code
`OUTPUT_FILTERED`.

### Limitations

- The defaults are pattern matches and are prone to false positives. Because every
  default guardrail blocks, ordinary prompts containing an email address, a phone number,
  an IP address, or words such as "act as", "simulate", "override" or "bypass" are
  rejected. There is currently no way to turn this off or switch to log-only from config.
- `Redact` and `Transform` actions do not modify the request. When the combined action
  is `Redact` the chat handler only logs it. `PiiGuardrail::transform` (which replaces
  matches with `[EMAIL REDACTED]`, `[PHONE REDACTED]`, etc.) exists but is not called
  on the request path.
- No Prometheus metrics are emitted for guardrails. Blocks are logged at `WARN` level
  (`Request blocked by guardrail: ...`).

## Configuration

`config.yaml` accepts a LiteLLM-shaped `guardrails:` list (`GuardrailConfig` in
`src/proxy/config/features.rs`) so that LiteLLM configs load without errors:

```yaml
guardrails:
  - guardrail_name: my-moderation
    litellm_params:
      guardrail: openai_moderation   # free-form string
      mode: pre_call
      default_on: true
      api_key: os.environ/OPENAI_API_KEY
```

The entries are deserialized but **not used**; they do not change which guardrails run.
Wiring configured guardrails into the server is on the roadmap (see
[../ROADMAP.md](../ROADMAP.md)).

## Library API

The framework is usable from Rust if you build your own `GuardrailManager`. These types
are public under `ultrallm::proxy::guardrails`:

- `Guardrail` trait: `name()`, `guardrail_type()`, `check_input()`, and optional
  `check_output()` / `transform()`.
- `GuardrailAction`: `Allow`, `Block`, `Redact`, `LogOnly`, `Transform`.
- `GuardrailManager::from_configs(Vec<guardrails::GuardrailConfig>)` builds a manager from
  `{ id, name, guardrail_type, enabled, action, params, priority }`. Supported
  `guardrail_type` values: `pii`, `prompt_injection`, `toxicity`, `regex`
  (`params.patterns: [[name, regex], ...]`, `params.block_on_match`), `max_length`
  (`params.max_chars`), `json_schema`, `open_ai_moderation`, `lakera`,
  `azure_content_safety`, `presidio`. `profanity` and `language` fall back to the toxicity
  check; `custom` always passes. Set `params.check_output: true` to register an entry as
  an output guardrail.
- `GuardrailManager::check_input()` / `check_output()` return a `GuardrailCheckResult`
  (`passed`, `action`, `results`, `blocked_by`). Checks run in order and stop at the
  first `Block`; a guardrail that errors is skipped with a warning.

Caveats for library users:

- `json_schema` only checks that the content parses as JSON; the `schema` param is
  ignored.
- Input guardrails are sorted by `priority` (highest first); output guardrails are not
  sorted.
- `check_output()` calls each guardrail's `check_input()`, so custom `check_output()`
  implementations are never invoked by the manager.

```rust
use ultrallm::proxy::guardrails::{GuardrailContext, GuardrailManager};

let manager = GuardrailManager::with_defaults();
let ctx = GuardrailContext { model: Some("gpt-4o".into()), ..Default::default() };
let result = manager.check_input("My SSN is 123-45-6789", &ctx).await;
assert!(!result.passed);
```

## See also

- [Plugin System](PLUGIN_SYSTEM.md): request hooks that can implement custom checks
- [Feedback API](FEEDBACK_API.md)

Known bugs in this area are tracked in [#15](https://github.com/goodput-dev/ultrallm/issues/15).
