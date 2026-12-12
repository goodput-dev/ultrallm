# @ultrallm/node

High-performance Node.js/TypeScript bindings for UltraLLM, providing unified access to 35+ LLM providers with intelligent routing, cost tracking, streaming support, and async APIs.

## Features

- **35+ LLM Providers**: OpenAI, Anthropic, Google, Azure, AWS Bedrock, Groq, Mistral, and more
- **Unified API**: Single interface for all providers with OpenAI-compatible format
- **Intelligent Routing**: Multiple strategies (latency, cost, round-robin, weighted, adaptive)
- **Cost Tracking**: Built-in pricing database with 800+ models
- **Streaming Support**: Async iterator and callback-based streaming
- **TypeScript Support**: Full type definitions included
- **Error Handling**: Typed error classes for authentication, rate limits, and more
- **High Performance**: Native Rust implementation via napi-rs

## Installation

### From Source (Development)

```bash
cd ultrallm-node

# Install dependencies
npm install

# Build native addon
npm run build

# Or for debug build
npm run build:debug
```

## Quick Start

### Simple Completion

```typescript
import { completion } from '@ultrallm/node';

// Async completion
const response = await completion({
  model: 'openai/gpt-4',
  messages: [{ role: 'user', content: 'Hello, how are you?' }],
});

console.log(response.choices[0].message.content);
```

### With Parameters

```typescript
import { completion } from '@ultrallm/node';

const response = await completion({
  model: 'anthropic/claude-3-5-sonnet-20241022',
  messages: [
    { role: 'system', content: 'You are a helpful assistant.' },
    { role: 'user', content: 'Explain quantum computing in simple terms.' },
  ],
  temperature: 0.7,
  maxTokens: 1000,
});

console.log(response.choices[0].message.content);
```

### Streaming

UltraLLM provides multiple ways to consume streaming responses:

#### Async Iterator (Recommended)

```typescript
import { createStream } from '@ultrallm/node/stream';

// Use as async iterator
for await (const chunk of createStream({
  model: 'openai/gpt-4',
  messages: [{ role: 'user', content: 'Count to 10 slowly' }],
})) {
  if (chunk.content) {
    process.stdout.write(chunk.content);
  }
}
console.log('\nDone!');
```

#### Callback-based Streaming

```typescript
import { completionStream, StreamEventType } from '@ultrallm/node';

await completionStream(
  {
    model: 'openai/gpt-4',
    messages: [{ role: 'user', content: 'Count to 10' }],
  },
  (event) => {
    if (event.type === StreamEventType.Chunk && event.chunk?.content) {
      process.stdout.write(event.chunk.content);
    } else if (event.type === StreamEventType.Error) {
      console.error('Stream error:', event.error);
    } else if (event.type === StreamEventType.Done) {
      console.log('\nStream complete');
    }
  }
);
```

#### Collect Stream to String

```typescript
import { collectStream } from '@ultrallm/node/stream';

const result = await collectStream({
  model: 'openai/gpt-4',
  messages: [{ role: 'user', content: 'Tell me a joke' }],
});

console.log(result.content);
console.log('Finish reason:', result.finishReason);
```

### Direct Provider Access

```typescript
import { Provider } from '@ultrallm/node';

// Create a provider instance
const provider = new Provider('openai/gpt-4');

// Execute completion
const response = await provider.chatCompletion(
  [{ role: 'user', content: 'Hello!' }],
  0.7, // temperature
  1000 // maxTokens
);

console.log(response.choices[0].message.content);
```

### Intelligent Routing

```typescript
import { Router } from '@ultrallm/node';

// Define multiple deployments
const router = new Router({
  models: [
    {
      name: 'gpt-4',
      provider: 'openai',
      model: 'gpt-4-turbo',
      apiKey: process.env.OPENAI_API_KEY,
      tags: ['us-region', 'production'],
    },
    {
      name: 'gpt-4',
      provider: 'azure',
      model: 'gpt-4',
      apiKey: process.env.AZURE_API_KEY,
      apiBase: 'https://my-resource.openai.azure.com',
      tags: ['eu-region', 'production'],
    },
    {
      name: 'claude-3',
      provider: 'anthropic',
      model: 'claude-3-5-sonnet-20241022',
      apiKey: process.env.ANTHROPIC_API_KEY,
    },
  ],
  strategy: 'latency', // Options: simple, round_robin, random, lowest_cost, weighted, latency, adaptive
  fallbacks: ['claude-3'],
});

// Route and execute
const response = await router.completion(
  'gpt-4',
  [{ role: 'user', content: 'Hello!' }],
  ['eu-region'] // Filter by tags
);

// Or route manually
const route = await router.route('gpt-4', ['us-region']);
console.log(`Routed to: ${route.provider}/${route.model}`);

// Check health
const stats = await router.getStats();
console.log(`Healthy: ${stats.healthyDeployments}/${stats.totalDeployments}`);
```

### Cost Tracking

```typescript
import { CostCalculator } from '@ultrallm/node';

const calc = new CostCalculator();

// Calculate cost for a completion
const cost = calc.calculateCost('gpt-4', 'openai', 1000, 500);
console.log(`Cost: $${cost.toFixed(6)}`);

// Get pricing info
const pricing = calc.getModelPricing('gpt-4', 'openai');
if (pricing) {
  console.log(`Input: $${pricing.inputCostPerMillion}/1M tokens`);
  console.log(`Output: $${pricing.outputCostPerMillion}/1M tokens`);
}

// Estimate tokens
const tokens = calc.estimateTokens('Hello, how are you today?');
console.log(`Estimated tokens: ${tokens}`);
```

### Error Handling

UltraLLM provides typed error classes for common error scenarios:

```typescript
import {
  completion,
  ProviderError,
  AuthenticationError,
  RateLimitError,
  ModelNotFoundError,
  isAuthenticationError,
  isRateLimitError,
  isModelNotFoundError,
} from '@ultrallm/node';

try {
  const response = await completion({
    model: 'openai/gpt-4',
    messages: [{ role: 'user', content: 'Hello!' }],
  });
} catch (error) {
  // Check error type using helper functions
  if (isAuthenticationError(error.message)) {
    console.error('Invalid API key - check your credentials');
  } else if (isRateLimitError(error.message)) {
    console.error('Rate limit exceeded - wait and retry');
  } else if (isModelNotFoundError(error.message)) {
    console.error('Model not found - check model name');
  } else {
    console.error('Provider error:', error.message);
  }
}

// Or create error instances for custom error handling
const authError = new AuthenticationError('Invalid API key', 'openai');
console.log(authError.name);     // "AuthenticationError"
console.log(authError.code);     // "authentication_error"
console.log(authError.status);   // 401
console.log(authError.provider); // "openai"
```

## API Reference

### Functions

#### `completion(options: CompletionOptions): Promise<CompletionResponse>`

Async completion request.

```typescript
interface CompletionOptions {
  model: string; // e.g., "openai/gpt-4"
  messages: Message[];
  apiKey?: string;
  stream?: boolean;
  temperature?: number;
  maxTokens?: number;
  topP?: number;
  frequencyPenalty?: number;
  presencePenalty?: number;
  stop?: string[];
}
```

#### `completionStream(options, callback): Promise<void>`

Streaming completion with callback.

```typescript
function completionStream(
  options: CompletionOptions,
  callback: (event: StreamEvent) => void
): Promise<void>;

interface StreamEvent {
  type: StreamEventType; // 'Chunk' | 'Error' | 'Done'
  chunk?: StreamChunk;
  error?: string;
}

interface StreamChunk {
  content?: string;
  finishReason?: string;
  index: number;
}
```

### Classes

#### `Provider`

Direct provider access for single-provider use cases.

```typescript
const provider = new Provider(model, apiKey?, apiBase?);
await provider.chatCompletion(messages, temperature?, maxTokens?);
```

**Properties:**
- `provider: string` - Provider name (readonly)
- `model: string` - Model name (readonly)

#### `Router`

Intelligent request routing across multiple deployments.

```typescript
const router = new Router(options);
await router.route(model, tags?, inputTokens?);
await router.completion(model, messages, tags?);
await router.getStats();
```

**Constructor Options:**
```typescript
interface RouterOptions {
  models: ModelDeploymentOptions[];
  strategy?: RoutingStrategy;
  fallbacks?: string[];
}
```

**Properties:**
- `deploymentCount: number` - Number of configured deployments (readonly)

#### `ModelDeployment`

Configuration for a model deployment.

```typescript
interface ModelDeploymentOptions {
  name: string; // User-facing name
  provider: string; // Provider name
  model: string; // Model ID
  apiKey?: string;
  apiBase?: string;
  tags?: string[];
  weight?: number;
  rpm?: number; // Requests per minute
  tpm?: number; // Tokens per minute
}
```

#### `CostCalculator`

Cost calculation with built-in pricing database.

```typescript
const calc = new CostCalculator();
calc.calculateCost(model, provider, inputTokens, outputTokens);
calc.getModelPricing(model, provider);
calc.estimateTokens(text);
```

#### Error Classes

```typescript
// Base error class
class ProviderError {
  message: string;
  code: string;
  status?: number;
  provider?: string;
}

// Authentication error (401)
class AuthenticationError {
  message: string;
  provider?: string;
  code: string;     // "authentication_error"
  status: number;   // 401
}

// Rate limit error (429)
class RateLimitError {
  message: string;
  provider?: string;
  retryAfter?: number;
  code: string;     // "rate_limit_error"
  status: number;   // 429
}

// Model not found error (404)
class ModelNotFoundError {
  message: string;
  model?: string;
  provider?: string;
  code: string;     // "model_not_found"
  status: number;   // 404
}
```

### Streaming Helpers

Import from `@ultrallm/node/stream`:

```typescript
import { createStream, collectStream, streamWithCallback } from '@ultrallm/node/stream';

// Async iterator
for await (const chunk of createStream(options)) { ... }

// Collect all chunks
const result = await collectStream(options);

// Callback per chunk
await streamWithCallback(options, (chunk) => { ... });
```

### Response Types

#### `CompletionResponse`

```typescript
interface CompletionResponse {
  id: string;
  model: string;
  choices: Choice[];
  usage: Usage;
  created: number;
}
```

#### `Choice`

```typescript
interface Choice {
  index: number;
  message: Message;
  finishReason?: string;
}
```

#### `Message`

```typescript
interface Message {
  role: string; // "user" | "assistant" | "system"
  content: string;
  name?: string;
}
```

#### `Usage`

```typescript
interface Usage {
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
}
```

#### `RouteResult`

```typescript
interface RouteResult {
  provider: string;
  model: string;
  deploymentId: string;
  estimatedCost?: number;
}
```

#### `RouterStats`

```typescript
interface RouterStats {
  totalModels: number;
  healthyDeployments: number;
  totalDeployments: number;
}
```

#### `ModelPricing`

```typescript
interface ModelPricing {
  inputCostPerMillion: number;
  outputCostPerMillion: number;
}
```

### Routing Strategies

| Strategy | Description |
|----------|-------------|
| `simple` | First available deployment (lowest overhead) |
| `round_robin` | Evenly distribute across deployments |
| `random` | Randomly select a deployment |
| `lowest_cost` | Select cheapest based on token pricing |
| `weighted` | Distribute based on configured weights |
| `latency` | Route to fastest responding deployment |
| `adaptive` | Combine latency, cost, and success rate |

## Environment Variables

API keys are read from environment variables if not provided:

- `OPENAI_API_KEY` - OpenAI
- `ANTHROPIC_API_KEY` - Anthropic
- `GOOGLE_API_KEY` - Google AI
- `AZURE_API_KEY` - Azure OpenAI
- `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` - AWS Bedrock
- `GROQ_API_KEY` - Groq
- `MISTRAL_API_KEY` - Mistral
- And more...

## Supported Providers

| Provider | Models |
|----------|--------|
| OpenAI | GPT-4, GPT-4 Turbo, GPT-3.5, o1, o1-mini |
| Anthropic | Claude 3.5, Claude 3, Claude 2 |
| Google | Gemini Pro, Gemini Ultra |
| Azure OpenAI | All OpenAI models via Azure |
| AWS Bedrock | Claude, Llama, Titan, Mistral |
| Groq | Llama 3, Mixtral, Gemma |
| Mistral | Mistral Large, Medium, Small |
| DeepSeek | DeepSeek Chat, Coder |
| xAI | Grok |
| Cohere | Command, Command-R |
| Together AI | Llama, Mistral, and more |
| Anyscale | Open source models |
| Perplexity | pplx-7b, pplx-70b |
| Fireworks | Fast inference models |
| DeepInfra | Open source models |
| Replicate | Various models |
| OpenRouter | Unified access to many providers |
| And more... | |

## Development

```bash
cd ultrallm-node

# Install dependencies
npm install

# Build debug
npm run build:debug

# Build release
npm run build

# Run tests
npm test

# Type checking
npx tsc --noEmit
```

## Platform Support

Prebuilt binaries are available for:

- Linux (x64, arm64)
- macOS (x64, arm64)
- Windows (x64)

## License

MIT License
