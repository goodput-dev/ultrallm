# Data files

## `model_prices_and_context_window.json`

The model cost and context-window map from [LiteLLM](https://github.com/BerriAI/litellm),
imported unchanged and embedded in the binary. UltraLLM uses it to price requests, to
estimate cost before a request, for the `lowest_cost`/`adaptive` routing strategies and
for `GET /model/info`.

- Source: https://github.com/BerriAI/litellm/blob/bbe6673db4dd7304fd7eb5d03cae89e8ba574262/model_prices_and_context_window.json
- Commit: `bbe6673db4dd7304fd7eb5d03cae89e8ba574262`
- Commit date: 2026-12-12T22:53:44Z
- Licence: MIT. The file sits at the root of the LiteLLM repository, outside its
  `enterprise/` directory, so the MIT licence in
  https://github.com/BerriAI/litellm/blob/main/LICENSE covers it.

Refresh it with `scripts/sync-model-prices.sh [REF]` (default `main`). The script pins
the commit SHA, validates the JSON and rewrites the lines above.

LiteLLM's licence notice, which applies to this file:

```
MIT License

Copyright (c) 2023 Berri AI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## `pricing.json`

UltraLLM's older, hand-maintained pricing table (19 models). It is now only a last-resort
fallback for models the LiteLLM map does not list (for example retired models such as
`claude-3-5-sonnet-20241022`).
