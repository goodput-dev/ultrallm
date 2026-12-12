# Guardrails Framework

UltraLLM provides a comprehensive guardrails framework for validating and sanitizing LLM requests and responses. Guardrails help ensure safety, compliance, and quality in your LLM applications.

## Overview

Guardrails are safety checks that run:
- **Before** sending requests to the LLM (input guardrails)
- **After** receiving responses from the LLM (output guardrails)

Each guardrail can:
- **Allow** - Let the request proceed
- **Block** - Reject the request with an error
- **Redact** - Remove sensitive content and proceed
- **Transform** - Modify content and proceed
- **LogOnly** - Log the detection but allow (shadow mode)

## Built-in Guardrails

### 1. PII Detection (`pii`)

Detects personally identifiable information including:
- Social Security Numbers (SSN): `XXX-XX-XXXX`
- Credit Card Numbers (Visa, MasterCard, Amex, Discover)
- Email Addresses
- Phone Numbers (US format)
- IP Addresses

```yaml
guardrails:
  - id: "pii_guard"
    name: "PII Detection"
    guardrail_type: pii
    enabled: true
    action: block  # or redact, log_only
    priority: 100
```

**Redaction mode** transforms detected PII:
```
Input:  "Contact me at john@example.com or 555-123-4567"
Output: "Contact me at [EMAIL REDACTED] or [PHONE REDACTED]"
```

### 2. Prompt Injection Detection (`prompt_injection`)

Detects common prompt injection attacks:
- "Ignore previous instructions"
- System prompt extraction attempts
- Role manipulation ("You are now...")
- Jailbreak patterns (DAN mode, developer mode)
- Delimiter attacks

```yaml
guardrails:
  - id: "injection_guard"
    name: "Prompt Injection"
    guardrail_type: prompt_injection
    enabled: true
    action: block
    priority: 90
```

### 3. Toxicity Detection (`toxicity`)

Detects harmful content including:
- Hate speech patterns
- Threat language
- Harassment content
- Self-harm encouragement

```yaml
guardrails:
  - id: "toxicity_guard"
    name: "Toxicity Filter"
    guardrail_type: toxicity
    enabled: true
    action: block
    priority: 80
```

### 4. Regex Pattern Matching (`regex`)

Define custom patterns to block or allow:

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
      block_on_match: true  # false = require match to pass
```

### 5. Maximum Length (`max_length`)

Enforce content length limits:

```yaml
guardrails:
  - id: "length_guard"
    name: "Max Length"
    guardrail_type: max_length
    enabled: true
    action: block
    params:
      max_chars: 100000  # Character limit
```

### 6. JSON Schema Validation (`json_schema`)

Validate JSON structure in requests:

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

## Configuration

### Full Configuration Example

```yaml
guardrails:
  # Input guardrails (check before LLM call)
  - id: "input_pii"
    name: "Input PII Guard"
    guardrail_type: pii
    enabled: true
    action: redact
    priority: 100
    params:
      check_output: false

  - id: "input_injection"
    name: "Prompt Injection Guard"
    guardrail_type: prompt_injection
    enabled: true
    action: block
    priority: 90

  - id: "input_length"
    name: "Max Input Length"
    guardrail_type: max_length
    enabled: true
    action: block
    params:
      max_chars: 50000

  # Output guardrails (check LLM response)
  - id: "output_pii"
    name: "Output PII Guard"
    guardrail_type: pii
    enabled: true
    action: redact
    priority: 100
    params:
      check_output: true

  - id: "output_toxicity"
    name: "Output Toxicity Guard"
    guardrail_type: toxicity
    enabled: true
    action: block
    params:
      check_output: true
```

### Priority

Guardrails run in priority order (highest first). Use priority to ensure critical checks run first:
- `100` - Highest priority (PII, critical security)
- `90` - High priority (injection detection)
- `80` - Medium priority (content moderation)
- `50` - Low priority (formatting, length)

## Actions

| Action | Behavior |
|--------|----------|
| `allow` | Always allow (no-op guardrail) |
| `block` | Reject request with 400 error |
| `redact` | Remove/mask detected content, continue |
| `transform` | Modify content, continue |
| `log_only` | Log detection, allow request (shadow mode) |

## API Response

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
        {
          "detection_type": "ssn",
          "confidence": 1.0
        }
      ]
    }
  }
}
```

## Programmatic Usage

### Creating Custom Guardrails

Implement the `Guardrail` trait:

```rust
use ultrallm::proxy::guardrails::{
    Guardrail, GuardrailResult, GuardrailAction, GuardrailContext, GuardrailType
};

pub struct MyCustomGuardrail {
    name: String,
    action: GuardrailAction,
}

#[async_trait]
impl Guardrail for MyCustomGuardrail {
    fn name(&self) -> &str {
        &self.name
    }

    fn guardrail_type(&self) -> GuardrailType {
        GuardrailType::Custom
    }

    async fn check_input(
        &self,
        content: &str,
        context: &GuardrailContext,
    ) -> Result<GuardrailResult> {
        // Your custom logic here
        let passed = !content.contains("forbidden");

        Ok(GuardrailResult {
            passed,
            guardrail_name: self.name.clone(),
            message: if passed { None } else {
                Some("Forbidden content detected".to_string())
            },
            detections: vec![],
            action: if passed {
                GuardrailAction::Allow
            } else {
                self.action.clone()
            },
            latency_ms: 0,
        })
    }
}
```

### Using GuardrailManager

```rust
use ultrallm::proxy::guardrails::{GuardrailManager, GuardrailContext};

// Create with defaults (PII, injection, toxicity, max_length)
let manager = GuardrailManager::with_defaults();

// Or create from config
let manager = GuardrailManager::from_configs(config.guardrails)?;

// Check input
let context = GuardrailContext {
    user_id: Some("user123".to_string()),
    model: Some("gpt-4".to_string()),
    ..Default::default()
};

let result = manager.check_input("User message here", &context).await;

if !result.passed {
    // Handle blocked request
    println!("Blocked by: {:?}", result.blocked_by);
}
```

## Best Practices

1. **Enable PII detection by default** - Protect user privacy in all environments
2. **Use shadow mode for new guardrails** - Set `action: log_only` initially to evaluate impact
3. **Set appropriate priorities** - Security guardrails should run first
4. **Monitor guardrail metrics** - Track block rates and false positives via Prometheus
5. **Layer guardrails** - Use multiple complementary checks for defense in depth

## Metrics

Guardrail metrics are exported to Prometheus:

```
# Guardrail check count by result
ultrallm_guardrail_checks_total{guardrail="pii_guard",result="passed"} 1000
ultrallm_guardrail_checks_total{guardrail="pii_guard",result="blocked"} 5

# Guardrail latency
ultrallm_guardrail_latency_ms{guardrail="pii_guard",quantile="0.99"} 2.5
```

## See Also

- [Routing System](ROUTING_SYSTEM.md) - Conditional routing with guardrail integration
- [Feedback API](FEEDBACK_API.md) - Collect feedback on guardrail decisions
- [Plugin System](PLUGIN_SYSTEM.md) - Custom hooks for advanced guardrail logic
