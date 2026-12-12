# Models API

List the models available through your UltraLLM deployment.

## List Models

### Endpoint

```
GET /v1/models
```

Requires the `read_models` permission.

### Headers

| Header | Required | Description |
|--------|----------|-------------|
| `Authorization` | Yes | `Bearer <api-key>` |

### Response

Models are the `model_name` entries from your `model_list` (aliases included),
deduplicated. `owned_by` is reported as `ultrallm`.

```json
{
  "object": "list",
  "data": [
    {
      "id": "gpt-4",
      "object": "model",
      "created": 1677610602,
      "owned_by": "ultrallm"
    },
    {
      "id": "claude-3-5-sonnet",
      "object": "model",
      "created": 1677610602,
      "owned_by": "ultrallm"
    }
  ]
}
```

### Example

```bash
curl http://localhost:4000/v1/models \
  -H "Authorization: Bearer $API_KEY"
```

### Python

```python
from openai import OpenAI

client = OpenAI(api_key="your-api-key", base_url="http://localhost:4000/v1")

models = client.models.list()
for model in models.data:
    print(model.id)
```

### JavaScript

```javascript
import OpenAI from 'openai';

const client = new OpenAI({
  apiKey: 'your-api-key',
  baseURL: 'http://localhost:4000/v1',
});

const models = await client.models.list();
for (const model of models.data) {
  console.log(model.id);
}
```

## Model Filtering

If an API key restricts `allowed_models`, only the allowed model names are returned.

```bash
# Key with allowed_models: ["gpt-4", "gpt-3.5-turbo"]
curl http://localhost:4000/v1/models \
  -H "Authorization: Bearer $RESTRICTED_KEY"
# Returns only gpt-4 and gpt-3.5-turbo
```

## Model Pricing

Pricing comes from UltraLLM's built-in pricing database and is served under the
spend/pricing routes, not under `/v1/models`:

```
GET /pricing/model?model=gpt-4
```

```bash
curl "http://localhost:4000/pricing/model?model=gpt-4" \
  -H "Authorization: Bearer $API_KEY"
```

To estimate the cost of a request before sending it:

```
POST /cost/estimate
```

See the [Admin API](admin.md#spend-pricing) for the full spend/pricing surface.
