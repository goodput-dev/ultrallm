# Model Routing System

The UltraLLM proxy includes a comprehensive model routing system with intelligent request distribution, automatic fallbacks, and retry logic.

## Features

### 1. Multiple Routing Strategies

- **Simple**: First available deployment (fastest, lowest overhead)
- **Round Robin**: Evenly distribute requests across deployments
- **Random**: Randomly select a deployment
- **Lowest Cost**: Select the cheapest deployment based on pricing
- **Weighted**: Distribute based on configured weights
- **Latency-Based**: Route to deployment with lowest average latency
- **Adaptive**: Intelligent routing combining latency, cost, and success rate
- **Semantic**: Intent-based routing using local embedding models (see [SEMANTIC_ROUTING.md](./SEMANTIC_ROUTING.md))

### 2. Automatic Fallback Chains

If a request fails, the router automatically tries alternative models:
- Configure fallback models in `router_settings.fallbacks`
- Exhausts all retries on primary model before trying fallbacks
- Maintains request history for debugging

### 3. Retry Logic with Exponential Backoff

- Configurable maximum retries (default: 3)
- Exponential backoff between retries (default: 2x factor)
- Maximum backoff limit (default: 60 seconds)
- Per-model retry tracking

### 4. Health-Based Routing

- Circuit breaker pattern for failing deployments
- Success rate tracking
- Average latency monitoring
- Automatic circuit opening/closing based on metrics

#### Circuit States:
- **Closed**: Normal operation, all requests flow
- **Open**: Deployment is unhealthy, requests blocked for 30 seconds
- **Half-Open**: Testing deployment with limited requests

### 5. Tag-Based Filtering

Route requests to specific deployments based on tags:

```yaml
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${OPENAI_API_KEY}
    tags:
      - "production"
      - "us-region"

  - model_name: gpt-4
    litellm_params:
      model: azure/gpt-4
      api_key: ${AZURE_API_KEY}
    tags:
      - "production"
      - "eu-region"

router_settings:
  enable_tag_filtering: true
```

Request with tags:
```bash
curl -X POST http://localhost:4000/v1/chat/completions \
  -d '{"model": "gpt-4", "messages": [...], "metadata": {"tags": ["eu-region"]}}'
```

### 6. Background Health Checks

Enable proactive health monitoring:

```yaml
general_settings:
  background_health_checks: true
  health_check_interval: 60  # seconds
```

Benefits:
- Detects unhealthy deployments before user requests
- Faster failover when issues arise
- Reduces user-visible errors

### 7. Load Balancing

Multiple deployments of the same model are automatically load-balanced:
```yaml
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${OPENAI_API_KEY}
      api_base: https://api.openai.com/v1

  - model_name: gpt-4  # Second deployment
    litellm_params:
      model: openai/gpt-4
      api_key: ${AZURE_OPENAI_API_KEY}
      api_base: https://your-azure.openai.azure.com
```

## Configuration

### Basic Configuration

```yaml
router_settings:
  routing_strategy: "simple"  # or "round_robin", "random", "lowest_cost", "weighted"
  fallbacks:
    - "gpt-3.5-turbo"  # Fallback if primary model fails
    - "claude-3-haiku"  # Second fallback
  retry_policy:
    max_retries: 3
    backoff_factor: 2.0
    max_backoff: 60
  timeout: 120  # Request timeout in seconds
```

### Strategy-Specific Configuration

#### Simple Strategy
```yaml
router_settings:
  routing_strategy: "simple"
```
- Always uses first available deployment
- Lowest latency, no overhead
- Best for single deployment scenarios

#### Round Robin Strategy
```yaml
router_settings:
  routing_strategy: "round_robin"
```
- Distributes requests evenly across deployments
- Perfect for load balancing
- Maintains internal counter

#### Random Strategy
```yaml
router_settings:
  routing_strategy: "random"
```
- Randomly selects a deployment
- Good for simple load distribution
- No state tracking required

#### Lowest Cost Strategy
```yaml
router_settings:
  routing_strategy: "lowest_cost"
```
- Calculates cost for each deployment
- Selects cheapest option
- Requires cost service to be enabled
- Considers:
  - Input/output token pricing
  - Provider-specific discounts
  - Estimated token usage

#### Weighted Strategy
```yaml
router_settings:
  routing_strategy: "weighted"
```
- Distributes based on configured weights
- Allows fine-grained control
- Weights set programmatically or via API

#### Latency-Based Strategy
```yaml
router_settings:
  routing_strategy: "latency"  # or "lowest_latency"
```
- Routes to deployment with lowest average response time
- Tracks latency using exponentially weighted moving average (EWMA)
- Adapts to changing performance conditions
- Requires minimum sample size before routing decisions
- Best for: latency-sensitive applications

**How it works:**
1. Each deployment's latency is tracked per request
2. EWMA smooths latency measurements (alpha=0.3 by default)
3. New deployments start with no stats (given priority for sampling)
4. Minimum 3 samples required before reliable routing

#### Adaptive Strategy
```yaml
router_settings:
  routing_strategy: "adaptive"
```
- Combines multiple factors for intelligent routing
- Weighted scoring across: latency (40%), cost (30%), success rate (30%)
- Self-tuning based on real-time performance
- Best for: production workloads requiring balance of speed, cost, and reliability

**Scoring Formula:**
```
score = (latency_weight × latency_score) +
        (cost_weight × cost_score) +
        (success_weight × success_score)
```

**Weights are configurable:**
```rust
AdaptiveStrategy::new(tracker, cost_service)
    .with_latency_weight(0.5)   // Prioritize speed
    .with_cost_weight(0.3)      // Consider cost
    .with_success_weight(0.2)   // Factor in reliability
```

#### Semantic Strategy (Intent-Based Routing)

```yaml
router_settings:
  routing_strategy: "semantic"

  semantic_routing:
    enabled: true
    embedding:
      provider: "local"
      model: "all-MiniLM-L6-v2"
    default_by_complexity:
      simple: "llama-3.1-8b"
      complex: "gpt-4o"
```

- **Content-aware**: Analyzes request semantics to determine intent
- **Specialized routing**: Routes code queries to CodeLlama, math to DeepSeek Math, etc.
- **Cost optimization**: Simple queries → cheap models, complex → powerful models
- **Local inference**: 5-20ms embedding latency using ONNX Runtime
- Best for: Multi-model deployments, cost optimization, specialized workloads

**Supported Intents:**
- Code, Math, Creative, Factual, Conversation, DocumentAnalysis, Translation, Vision

**Complexity Levels:**
- Simple → Llama 3.1 8B ($0.0002/1K)
- Moderate → GPT-4o-mini ($0.00015/1K)
- Complex → GPT-4o ($0.03/1K)
- Expert → Claude 3.5 Sonnet ($0.015/1K)

For complete documentation, see [SEMANTIC_ROUTING.md](./SEMANTIC_ROUTING.md).

## Usage Examples

### Example 1: High Availability with Fallbacks

```yaml
model_list:
  # Primary deployment (Azure OpenAI)
  - model_name: gpt-4-turbo
    litellm_params:
      model: azure/gpt-4-turbo
      api_key: ${AZURE_API_KEY}
      api_base: ${AZURE_ENDPOINT}
    rpm: 1000
    tpm: 150000

router_settings:
  routing_strategy: "simple"
  fallbacks:
    - "gpt-4"  # Fallback to standard GPT-4
    - "claude-3-5-sonnet"  # Then try Claude
  retry_policy:
    max_retries: 2
    backoff_factor: 2.0
```

**Behavior**:
1. Try gpt-4-turbo (2 retries with backoff)
2. If still failing, try gpt-4 (2 retries)
3. Finally try claude-3-5-sonnet (2 retries)

### Example 2: Load Balancing Across Regions

```yaml
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${OPENAI_KEY_US}
      api_base: https://api.openai.com/v1
    rpm: 500

  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${OPENAI_KEY_EU}
      api_base: https://api.openai.com/v1
    rpm: 500

router_settings:
  routing_strategy: "round_robin"
  retry_policy:
    max_retries: 1
```

**Behavior**: Requests alternate between US and EU deployments

### Example 3: Cost Optimization

```yaml
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${OPENAI_API_KEY}

  - model_name: gpt-4
    litellm_params:
      model: azure/gpt-4
      api_key: ${AZURE_API_KEY}
      api_base: ${AZURE_ENDPOINT}

router_settings:
  routing_strategy: "lowest_cost"
```

**Behavior**: Always routes to the cheapest deployment based on real pricing

### Example 4: Latency-Optimized Routing

```yaml
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: ${OPENAI_API_KEY}
      api_base: https://api.openai.com/v1

  - model_name: gpt-4
    litellm_params:
      model: azure/gpt-4
      api_key: ${AZURE_API_KEY}
      api_base: ${AZURE_US_EAST_ENDPOINT}

  - model_name: gpt-4
    litellm_params:
      model: azure/gpt-4
      api_key: ${AZURE_API_KEY}
      api_base: ${AZURE_EU_WEST_ENDPOINT}

router_settings:
  routing_strategy: "latency"
  retry_policy:
    max_retries: 2
```

**Behavior**:
- Initially samples all deployments to gather latency data
- After warmup period, routes requests to fastest responding deployment
- Automatically adapts if a deployment becomes slower

### Example 5: Adaptive Multi-Factor Routing

```yaml
model_list:
  - model_name: claude-3
    litellm_params:
      model: anthropic/claude-3-sonnet-20240229
      api_key: ${ANTHROPIC_API_KEY}

  - model_name: claude-3
    litellm_params:
      model: bedrock/anthropic.claude-3-sonnet-20240229-v1:0
      api_key: ${AWS_ACCESS_KEY}

router_settings:
  routing_strategy: "adaptive"
  fallbacks:
    - "claude-3-haiku"
```

**Behavior**:
- Balances latency (40%), cost (30%), and success rate (30%)
- Routes more traffic to reliable, fast, cost-effective deployments
- Automatically reduces traffic to struggling deployments

### Example 6: Semantic Routing for Cost Optimization

```yaml
model_list:
  # Cost-effective for simple queries
  - model_name: llama-3.1-8b
    litellm_params:
      model: together_ai/meta-llama/Meta-Llama-3.1-8B-Instruct-Turbo
      api_key: ${TOGETHER_API_KEY}
    tags: [simple, cheap]

  # Code specialist
  - model_name: codellama-34b
    litellm_params:
      model: ollama/codellama:34b
      api_base: http://localhost:11434
    tags: [code]

  # Math specialist
  - model_name: deepseek-math
    litellm_params:
      model: deepseek/deepseek-math-7b-instruct
      api_key: ${DEEPSEEK_API_KEY}
    tags: [math]

  # Powerful general model
  - model_name: gpt-4o
    litellm_params:
      model: openai/gpt-4o
      api_key: ${OPENAI_API_KEY}
    tags: [powerful]

router_settings:
  routing_strategy: "semantic"

  semantic_routing:
    enabled: true

    embedding:
      provider: "local"
      model: "all-MiniLM-L6-v2"
      num_threads: 4
      cache_embeddings: true

    default_similarity_threshold: 0.75
    use_complexity: true

    default_by_complexity:
      simple: "llama-3.1-8b"      # $0.0002/1K tokens
      moderate: "gpt-4o-mini"      # $0.00015/1K tokens
      complex: "gpt-4o"            # $0.03/1K tokens

  fallbacks:
    - "gpt-4o"
```

**Behavior**:
- "Hello, how are you?" → Routes to llama-3.1-8b (90% cost savings)
- "Write a Python function" → Routes to codellama-34b (specialized)
- "Solve ∫x²dx" → Routes to deepseek-math (specialized)
- "Analyze trade-offs between..." → Routes to gpt-4o (complex reasoning)

**Typical Cost Savings**: 70-90% for workloads with many simple queries.

## Health Monitoring

### Circuit Breaker Thresholds

- **Open Circuit**: Success rate < 50% over 10+ requests
- **Half-Open**: After 30 seconds in open state
- **Close Circuit**: Success rate > 70% in half-open state

### Metrics Tracked

- Total requests
- Successful requests
- Failed requests
- Success rate (%)
- Average latency (ms)
- Circuit state

### Example Health Stats

```rust
let stats = router.get_stats().await;

// Output:
RouterStats {
    total_models: 5,
    healthy_deployments: 4,
    total_deployments: 6,
    deployment_stats: {
        "gpt-4:openai/gpt-4:default": ProviderHealth {
            is_healthy: true,
            total_requests: 1000,
            successful_requests: 995,
            failed_requests: 5,
            success_rate: 0.995,
            avg_latency_ms: 1250.5,
            circuit_state: Closed,
        },
        ...
    }
}
```

## API Integration

### Programmatic Usage

```rust
use ultrallm::proxy::router::ModelRouter;

// Create router
let router = ModelRouter::new(models, settings, Some(cost_service));

// Execute request with automatic retries and fallbacks
let (response, route) = router.execute_with_retries(
    "gpt-4",
    Some(1000), // estimated input tokens
    |provider| async move {
        provider.chat_completion(messages, params).await
    }
).await?;

println!("Response served by deployment {}", route.deployment_id);

// Get health statistics
let stats = router.get_stats().await;
println!("Healthy deployments: {}/{}",
    stats.healthy_deployments,
    stats.total_deployments
);
```

## Performance Considerations

### Strategy Overhead

| Strategy | Overhead | Use Case |
|----------|----------|----------|
| Simple | Minimal | Single deployment, lowest latency |
| Round Robin | Low | Even distribution, multiple deployments |
| Random | Low | Simple load balancing |
| Lowest Cost | Medium | Cost optimization, pricing queries |
| Weighted | Low | Fine-grained control |
| Latency | Low | Performance-critical applications |
| Adaptive | Medium | Production workloads needing balanced optimization |
| Semantic | Low-Medium (5-20ms) | Multi-model routing, cost optimization, specialized workloads |

### Best Practices

1. **Use Simple for single deployments** - No overhead, fastest response
2. **Use Round Robin for load balancing** - Predictable distribution
3. **Use Lowest Cost when cost matters** - Accept small latency overhead
4. **Use Semantic for multi-model deployments** - Route by content type
5. **Configure appropriate retry limits** - Balance reliability vs latency
6. **Monitor health metrics** - Track circuit breaker states
7. **Set reasonable fallbacks** - Similar capability models

## Troubleshooting

### All Requests Failing

```
Error: All retries exhausted for model 'gpt-4' and fallbacks
```

**Causes**:
- All deployments are unhealthy
- Network connectivity issues
- Invalid API keys
- Provider outages

**Solution**:
1. Check health stats: `router.get_stats().await`
2. Verify API keys are valid
3. Check provider status pages
4. Review circuit breaker states

### Circuit Breaker Stuck Open

**Symptoms**: Deployment marked unhealthy even though provider is working

**Solution**:
```rust
// Reset health statistics
router.health_checker.reset_deployment("deployment-id").await;
```

### High Latency

**Causes**:
- Cost calculation overhead (lowest_cost strategy)
- Too many retries
- Circuit breaker testing

**Solutions**:
- Switch to simple/round_robin strategy
- Reduce max_retries
- Increase circuit breaker thresholds

## Monitoring

### Recommended Metrics

- Request success rate by deployment
- Average latency by deployment
- Circuit breaker state changes
- Fallback invocation count
- Retry attempt distribution

### Example Prometheus Queries

```promql
# Success rate
sum(rate(llm_requests_total{status="success"}[5m])) by (deployment)
/ sum(rate(llm_requests_total[5m])) by (deployment)

# Circuit breaker states
llm_circuit_state{state="open"}

# Fallback usage
rate(llm_fallback_attempts_total[5m])
```

## Advanced Topics

### Custom Routing Logic

For custom routing logic beyond the provided strategies, implement the `RoutingStrategy` trait:

```rust
use ultrallm::proxy::router::strategy::{RoutingStrategy, RouteDecision};

struct CustomStrategy;

#[async_trait]
impl RoutingStrategy for CustomStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        // Your custom logic here
        todo!()
    }

    fn name(&self) -> &str {
        "custom"
    }
}
```

### Dynamic Weight Updates

```rust
if let RoutingStrategy::Weighted(weighted) = &router.strategy {
    weighted.set_weight("gpt-4:openai".to_string(), 0.7).await;
    weighted.set_weight("gpt-4:azure".to_string(), 0.3).await;
}
```

This gives 70% of traffic to OpenAI, 30% to Azure.
