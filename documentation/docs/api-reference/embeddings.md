# Embeddings API

Create text embeddings using OpenAI-compatible API.

## Endpoint

```
POST /v1/embeddings
```

## Request

### Headers

| Header | Required | Description |
|--------|----------|-------------|
| `Authorization` | Yes | `Bearer <api-key>` |
| `Content-Type` | Yes | `application/json` |

### Body

```json
{
  "model": "text-embedding-3-small",
  "input": "The quick brown fox jumps over the lazy dog"
}
```

### Parameters

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `model` | string | No | Embedding model name. Falls back to `general_settings.embedding_model` (default `text-embedding-ada-002`) if omitted. |
| `input` | string/array | Yes | Text(s) to embed |
| `encoding_format` | string | No | `float` or `base64`. Default: `float` |
| `dimensions` | integer | No | Output dimensions (if model supports) |

### Input Formats

Single text:

```json
{
  "input": "Hello world"
}
```

Multiple texts:

```json
{
  "input": [
    "Hello world",
    "Goodbye world"
  ]
}
```

## Response

```json
{
  "object": "list",
  "data": [
    {
      "object": "embedding",
      "embedding": [0.0023064255, -0.009327292, ...],
      "index": 0
    }
  ],
  "model": "text-embedding-3-small",
  "usage": {
    "prompt_tokens": 8,
    "total_tokens": 8
  }
}
```

### Response Fields

| Field | Type | Description |
|-------|------|-------------|
| `object` | string | Always "list" |
| `data` | array | Array of embedding objects |
| `model` | string | Model used |
| `usage` | object | Token usage |

### Embedding Object

| Field | Type | Description |
|-------|------|-------------|
| `object` | string | Always "embedding" |
| `embedding` | array | Vector of floats |
| `index` | integer | Position in input array |

## Examples

### cURL

```bash
curl -X POST http://localhost:4000/v1/embeddings \
  -H "Authorization: Bearer $API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "model": "text-embedding-3-small",
    "input": "Hello world"
  }'
```

### Python

```python
from openai import OpenAI

client = OpenAI(
    api_key="your-api-key",
    base_url="http://localhost:4000/v1"
)

# Single embedding
response = client.embeddings.create(
    model="text-embedding-3-small",
    input="Hello world"
)
embedding = response.data[0].embedding
print(f"Embedding dimension: {len(embedding)}")

# Batch embeddings
response = client.embeddings.create(
    model="text-embedding-3-small",
    input=[
        "Hello world",
        "Goodbye world",
        "How are you?"
    ]
)
for item in response.data:
    print(f"Index {item.index}: {len(item.embedding)} dimensions")
```

### JavaScript

```javascript
import OpenAI from 'openai';

const client = new OpenAI({
  apiKey: 'your-api-key',
  baseURL: 'http://localhost:4000/v1',
});

const response = await client.embeddings.create({
  model: 'text-embedding-3-small',
  input: 'Hello world',
});

console.log(`Dimensions: ${response.data[0].embedding.length}`);
```

## Supported Models

| Model | Dimensions | Provider |
|-------|------------|----------|
| `text-embedding-3-small` | 1536 | OpenAI |
| `text-embedding-3-large` | 3072 | OpenAI |
| `text-embedding-ada-002` | 1536 | OpenAI |
| `embed-english-v3.0` | 1024 | Cohere |
| `embed-multilingual-v3.0` | 1024 | Cohere |
| `voyage-large-2` | 1536 | Voyage AI |

## Configuration

```yaml
model_list:
  - model_name: "text-embedding-3-small"
    litellm_params:
      model: "openai/text-embedding-3-small"
      api_key: "${OPENAI_API_KEY}"

  - model_name: "embed-english"
    litellm_params:
      model: "cohere/embed-english-v3.0"
      api_key: "${COHERE_API_KEY}"
```

## Use Cases

### Semantic Search

```python
import numpy as np

def cosine_similarity(a, b):
    return np.dot(a, b) / (np.linalg.norm(a) * np.linalg.norm(b))

# Embed documents
docs = ["Python programming", "Machine learning", "Web development"]
doc_embeddings = client.embeddings.create(
    model="text-embedding-3-small",
    input=docs
).data

# Embed query
query = "AI and data science"
query_embedding = client.embeddings.create(
    model="text-embedding-3-small",
    input=query
).data[0].embedding

# Find most similar
similarities = [
    cosine_similarity(query_embedding, doc.embedding)
    for doc in doc_embeddings
]
best_match = docs[np.argmax(similarities)]
```

### Caching

Embedding responses honor the global cache configuration:

```yaml
caching:
  cache_type: "memory"   # memory | redis | database
  default_ttl: 86400     # 24 hours
```

See the [Caching configuration](../configuration/overview.md#caching) for details.

## Reranking

UltraLLM also exposes a Cohere/LiteLLM-compatible reranking endpoint:

```
POST /v1/rerank
```

```json
{
  "model": "rerank-english-v3.0",
  "query": "What is the capital of France?",
  "documents": ["Paris is the capital of France.", "Berlin is in Germany."],
  "top_n": 1,
  "return_documents": true
}
```

Response:

```json
{
  "id": "rerank-…",
  "model": "rerank-english-v3.0",
  "results": [
    { "index": 0, "relevance_score": 0.98, "document": {"text": "Paris is the capital of France."} }
  ]
}
```

## Error Responses

### 400 Bad Request

```json
{
  "error": {
    "message": "Input too long: maximum 8192 tokens",
    "type": "invalid_request_error",
    "code": "context_length_exceeded"
  }
}
```

### 429 Rate Limited

```json
{
  "error": {
    "message": "Rate limit exceeded",
    "type": "rate_limit_error"
  }
}
```
