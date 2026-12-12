# Guardrails

UltraLLM provides a guardrails framework for content safety and compliance — checks that validate and sanitize requests before they reach the LLM and responses before they reach the caller.

Guardrails are part of the **free, open-source core**, and they are **secure by default**: when a guardrail check errors out, UltraLLM **fails closed** (blocks the request) rather than letting unchecked traffic through. This is a deliberate contrast with gateways that fail open on guardrail errors. See [Trust & Security](../security/index.md) for the broader hardening posture.

## Overview

Guardrails run at two points in the request lifecycle:

- **Input guardrails** — validate user input before sending to the LLM.
- **Output guardrails** — filter, redact, or modify the LLM response before returning it.

Each guardrail returns one of these actions:

| Action | Behavior |
|--------|----------|
| `allow` | Let the request proceed (no-op) |
| `block` | Reject the request with a `400` error |
| `redact` | Remove or mask detected content, then continue |
| `transform` | Modify content, then continue |
| `log_only` | Log the detection but allow the request (shadow mode) |

## Built-in Guardrails

These run locally — fast, no external dependencies.

| Type (`guardrail_type`) | Description |
|-------------------------|-------------|
| `pii` | Detect (and optionally redact) PII: SSN, credit cards, email, phone, IP addresses |
| `prompt_injection` | Detect injection / jailbreak attempts ("ignore previous instructions", role manipulation, DAN/developer-mode, delimiter attacks) |
| `toxicity` | Detect hate speech, threats, harassment, self-harm encouragement |
| `regex` | Match custom regex patterns to block or require |
| `max_length` | Enforce content length limits |
| `json_schema` | Validate request/response JSON structure |

## Configuration

Built-in guardrails are configured as a list. Each entry has an `id`, a `guardrail_type`, an `action`, and an optional `priority` (higher runs first).

```yaml
guardrails:
  # Input PII guard — redact before the request leaves your boundary
  - id: "input_pii"
    name: "Input PII Guard"
    guardrail_type: pii
    enabled: true
    action: redact
    priority: 100
    params:
      check_output: false

  # Prompt injection — block manipulation attempts
  - id: "input_injection"
    name: "Prompt Injection Guard"
    guardrail_type: prompt_injection
    enabled: true
    action: block
    priority: 90

  # Output toxicity — check the model's response
  - id: "output_toxicity"
    name: "Output Toxicity Guard"
    guardrail_type: toxicity
    enabled: true
    action: block
    params:
      check_output: true
```

### PII Detection

```yaml
guardrails:
  - id: "pii_guard"
    name: "PII Detection"
    guardrail_type: pii
    enabled: true
    action: redact   # block, redact, or log_only
    priority: 100
```

Redaction transforms detected entities:

```
Input:  "Contact me at john@example.com or 555-123-4567"
Output: "Contact me at [EMAIL REDACTED] or [PHONE REDACTED]"
```

### Prompt Injection Detection

```yaml
guardrails:
  - id: "injection_guard"
    name: "Prompt Injection"
    guardrail_type: prompt_injection
    enabled: true
    action: block
    priority: 90
```

### Toxicity Detection

```yaml
guardrails:
  - id: "toxicity_guard"
    name: "Toxicity Filter"
    guardrail_type: toxicity
    enabled: true
    action: block
    priority: 80
```

### Regex Patterns

```yaml
guardrails:
  - id: "custom_regex"
    name: "Custom Patterns"
    guardrail_type: regex
    enabled: true
    action: block
    params:
      patterns:
        - ["api_key", "(?i)api[_-]?key\\s*[:=]\\s*['\"]?[a-zA-Z0-9]{20,}"]
        - ["password", "(?i)password\\s*[:=]\\s*['\"]?\\S+"]
      block_on_match: true   # false = require a match to pass
```

### Maximum Length

```yaml
guardrails:
  - id: "length_guard"
    name: "Max Length"
    guardrail_type: max_length
    enabled: true
    action: block
    params:
      max_chars: 100000
```

### JSON Schema Validation

```yaml
guardrails:
  - id: "schema_guard"
    name: "JSON Validation"
    guardrail_type: json_schema
    enabled: true
    action: block
    params:
      schema:
        type: object
        required: ["query"]
        properties:
          query:
            type: string
            minLength: 1
```

## Priority

Guardrails run in priority order, highest first. Use priority to make critical checks run before cheaper ones:

- `100` — highest (PII, critical security)
- `90` — high (injection detection)
- `80` — medium (content moderation)
- `50` — low (formatting, length)

## Blocked Request Response

When a guardrail blocks a request:

```json
{
  "error": {
    "type": "guardrail_blocked",
    "code": "BAD_REQUEST",
    "message": "Request blocked by guardrail: pii_guard",
    "details": {
      "guardrail": "Input PII Guard",
      "detections": [
        { "detection_type": "ssn", "confidence": 1.0 }
      ]
    }
  }
}
```

## External Guardrail Providers

For production-grade accuracy, UltraLLM integrates with external moderation and safety APIs. These are configured using the LiteLLM-compatible schema, so existing LiteLLM guardrail configs carry over.

```yaml
guardrails:
  - guardrail_name: "moderation"
    litellm_params:
      guardrail: openai_moderation   # openai_moderation | lakera | azure_content_safety | presidio
      mode: pre_call                 # pre_call | post_call | during_call | logging_only
      default_on: true               # apply to all requests
      api_key: "${OPENAI_API_KEY}"
      threshold: 0.5
      categories:
        - hate
        - harassment
        - self-harm
        - sexual
        - violence
```

### Supported providers

| `guardrail` | Provider | Best for |
|-------------|----------|----------|
| `openai_moderation` | OpenAI Moderation API | Free, fast (~100–200ms) content classification |
| `lakera` | [Lakera Guard](https://lakera.ai) | Prompt injection and jailbreak detection |
| `azure_content_safety` | [Azure AI Content Safety](https://azure.microsoft.com/products/ai-services/content-safety) | Enterprise moderation, custom blocklists, SLAs |
| `presidio` | [Microsoft Presidio](https://github.com/microsoft/presidio) (self-hosted) | Advanced PII detection, 40+ entity types |

#### Lakera AI

```yaml
guardrails:
  - guardrail_name: "lakera"
    litellm_params:
      guardrail: lakera
      mode: pre_call
      api_key: "${LAKERA_API_KEY}"
      api_base: "https://api.lakera.ai/v1/prompt_injection"   # optional
      threshold: 0.5
```

#### Azure Content Safety

```yaml
guardrails:
  - guardrail_name: "azure_cs"
    litellm_params:
      guardrail: azure_content_safety
      mode: pre_call
      api_key: "${AZURE_CS_KEY}"
      api_base: "${AZURE_CS_ENDPOINT}"
      threshold: 0.3   # maps to the 0–6 severity scale; 0.3 blocks severity 2+
      categories: [Hate, Violence, SelfHarm, Sexual]
```

#### Presidio (self-hosted PII)

```yaml
guardrails:
  - guardrail_name: "presidio"
    litellm_params:
      guardrail: presidio
      mode: pre_call
      api_base: "http://presidio-analyzer:5001"
```

```bash
# Run Presidio analyzer (and optionally the anonymizer for masking)
docker run -d -p 5001:5001 mcr.microsoft.com/presidio-analyzer:latest
docker run -d -p 5002:5002 mcr.microsoft.com/presidio-anonymizer:latest
```

## Execution Order and Failure Behavior

1. Built-in guardrails run first (local, fast), in priority order.
2. If they pass, external guardrails run.
3. The request is blocked if **any** guardrail fails.

**Fail-closed by default.** If a guardrail's evaluation errors — including an external provider being unavailable — UltraLLM blocks the request rather than letting it through unchecked. This is the secure-by-default behavior; if you would rather tolerate external outages, use `mode: logging_only` for that provider to run it in shadow mode.

## Custom Guardrails

Implement the `Guardrail` trait to add your own checks:

```rust
use ultrallm::proxy::guardrails::{
    Guardrail, GuardrailResult, GuardrailAction, GuardrailContext, GuardrailType
};

#[async_trait]
impl Guardrail for MyCustomGuardrail {
    fn name(&self) -> &str { &self.name }
    fn guardrail_type(&self) -> GuardrailType { GuardrailType::Custom }

    async fn check_input(&self, content: &str, ctx: &GuardrailContext) -> Result<GuardrailResult> {
        let passed = !content.contains("forbidden");
        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name.clone(),
            message: if passed { None } else { Some("Forbidden content".into()) },
            detections: vec![],
            action: if passed { GuardrailAction::Allow } else { self.action.clone() },
            latency_ms: 0,
        })
    }
}
```

You can also enforce custom safety logic from a [plugin](plugins.md) — inspect the request in `on_request` and set `ctx.abort` to block it.

## Metrics

Guardrail outcomes are exported to Prometheus (see [Telemetry](telemetry.md)):

```
ultrallm_guardrail_checks_total{guardrail="pii_guard",result="passed"} 1000
ultrallm_guardrail_checks_total{guardrail="pii_guard",result="blocked"} 12
```

## Best Practices

1. **Enable PII detection in every environment** — protect user privacy by default.
2. **Roll out new guardrails in shadow mode** — start with `action: log_only` / `mode: logging_only` to measure impact before enforcing.
3. **Set priorities deliberately** — security checks should run first.
4. **Layer built-in and external checks** — defense in depth: fast local checks plus higher-accuracy external APIs.
5. **Keep external checks behind your fail-closed posture** — external guardrails add 50–200ms; for traffic that must never be unchecked, leave them enforcing rather than logging-only.
6. **Monitor block rates** — watch Prometheus metrics for false positives.
7. **Run `ultrallm doctor`** — the hardening check flags weak secrets, wildcard CORS, and SSRF-prone endpoints alongside your guardrail config. See [Trust & Security](../security/index.md).

## See Also

- [Trust & Security](../security/index.md) — secure-by-default hardening, `ultrallm doctor`
- [Plugins](plugins.md) — custom guardrail logic via the `on_guardrail` hook
- [Guardrails reference](../../../docs/GUARDRAILS.md) — full framework details
