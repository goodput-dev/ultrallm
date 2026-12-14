# Rhai Plugin System

Plugins are [Rhai](https://rhai.rs/) scripts that the server compiles once at startup and calls at fixed points while it handles `/v1/chat/completions`. They need the `plugins` Cargo feature, which the default `full` build includes. Start with [PLUGIN_QUICKSTART.md](PLUGIN_QUICKSTART.md).

## Loading

```yaml
plugins:                 # alias of ultrallm_plugins
  enabled: true
  directory: ./plugins   # optional: load every *.rhai here
  plugins:               # optional: explicit list, loaded in addition to the directory
    - path: ./plugins/guard.rhai
      name: guard
      version: "1.0.0"
      hooks: [on_request]
      priority: 100      # higher runs first
      enabled: true
      description: "..."  # optional
      author: "..."       # optional
      config: {}          # optional, see "Current limits"
```

- An explicit entry requires `path`, `name`, `version`, `hooks`, `priority` and `enabled`.
- In `directory` mode, each `x.rhai` uses a companion `x.toml` with the same keys at the **top level** (no `[metadata]` table), including `path`. Without a `.toml` the script loads with an empty `hooks` list and never runs.
- If any `.toml` in the directory fails to parse, loading of the remaining files in that directory stops (logged as `Failed to load plugins from directory`).
- A script that fails to compile, or that declares a hook it does not define, is skipped with an error log.
- Plugins load only at startup. There is no reload or admin API for plugins.

## Hooks

The hook names are `on_request`, `on_auth`, `on_route`, `on_cache_check`, `on_cache_hit`, `on_budget_check`, `on_provider_request`, `on_provider_response`, `on_cost_calculate`, `on_cache_store`, `on_budget_update`, `on_log`, `on_webhook`, `on_response`, `on_error` and `on_complete`. Only some are ever called, and only on `/v1/chat/completions`:

| Hook | Non-streaming request | Streaming request (`"stream": true`) |
|---|---|---|
| `on_request` | before the pipeline (before auth, so `user_id` is null) | after auth. Returning a string aborts with 400. |
| `on_provider_response` | after the provider call succeeds | not called |
| `on_response` | after the pipeline succeeds | when the stream starts (`response.data` is `{"streaming": true}`). Returning a string aborts with 400. |
| `on_error` | when a stage fails | when a guardrail blocks or the upstream call fails |
| `on_complete` | after `on_response` or `on_error` | after `on_response` or `on_error` |

The other eleven hooks are defined but never invoked.

**Non-streaming requests:** each hook receives a fresh context with only `request.model`, `request.messages`, `request.params`, `request.stream` and the ids filled in. `request.headers` is empty, `response`/`cost`/`routing`/`cache`/`budget` are null and `metadata` is empty. The hook's return value is **ignored**, so it cannot modify or abort the request.

**Streaming requests:** one context is carried from hook to hook, so `metadata` set in `on_request` is visible later. A returned string aborts the request. A returned map replaces the context the next hooks see, but changes to `request` are **not** applied to the upstream call.

## Return values

| Hook returns | Effect |
|---|---|
| nothing / `()` | continue with the unchanged context |
| a string | abort with that message (`ABORT:` prefix optional, stripped). Honoured only where noted above. |
| the context map | becomes the context for the next plugin and later hooks (streaming only). It must still deserialize as a context, otherwise the plugin counts as failed. |

A plugin that raises an error, hits a limit or returns a malformed context is logged and skipped. The request continues (fails open).

## Context

```text
ctx.request_id            new UUID per hook call (not the HTTP request id)
ctx.user_id, ctx.api_key_id   string or ()
ctx.request.model, .messages, .params (map), .stream (bool), .headers (map)
ctx.response              () or #{ data, status_code, headers, latency_ms }
ctx.cost                  () or #{ input_tokens, output_tokens, total_cost, input_cost, output_cost, provider }
ctx.routing, ctx.cache, ctx.budget    always () today
ctx.metadata              map for your own data
ctx.started_at            epoch milliseconds
```

Check for `()` before you dereference optional fields.

## Functions

These work in any hook:

| Function | Notes |
|---|---|
| `log_info/log_warn/log_error/log_debug(msg)` | `tracing` with target `plugin` |
| `now()`, `uuid()`, `hash(s)` | epoch ms, UUID v4, SHA-256 hex string |
| `json_parse(s)`, `json_stringify(v)` | |
| `starts_with`, `ends_with`, `to_lowercase`, `to_uppercase`, `trim`, `split(s, sep)`, `join(arr, sep)` | |
| `regex_match(pattern, text)`, `regex_replace(pattern, text, replacement)` | Rust `regex` syntax. Write patterns as backtick strings, because Rhai has no `r"..."` raw strings. |
| `min`, `max`, `abs`, `clamp` | integers only |
| `array_unique(arr)` | |
| `map_get(map, key, default)`, `map_has`, `map_keys`, `map_values` | |
| `get_secret(name)` | reads env var `PLUGIN_<NAME>` (upper-cased), or `()` |

Rhai's own built-ins (string `.contains()`, `.len()`, array methods and so on) are also available.

Registered but not usable yet:

- `cache_set/cache_get/cache_delete/cache_exists` and `metric_increment/metric_increment_by/metric_gauge/metric_histogram` call `Handle::block_on` from inside the async runtime and will panic when a hook calls them.
- `http_get/http_post/http_put/http_delete` are only registered when the manager is given an HTTP client, and the server never gives it one, so calling them is an "unknown function" error.

## Example

```rhai
fn on_request(ctx) {
    let text = json_stringify(ctx.request.messages);
    if regex_match(`\d{3}-\d{2}-\d{4}`, text) {
        return "ABORT:SSN-like pattern in prompt";
    }
    log_info(`model=${ctx.request.model} user=${ctx.user_id}`);
}
```

On a streaming request this rejects prompts that match the pattern. On a non-streaming request it only logs.

## Sandboxing and limits

Rhai scripts have no file-system, network or process access except through the functions above. The engine limits each call to 100,000 operations, an expression depth of 128, 1 MB strings, and 10,000 elements per array or map. There is no memory or wall-clock limit beyond these.

## Current limits

- Only `/v1/chat/completions` runs plugins. Embeddings and the other endpoints do not.
- Non-streaming hooks are observe-only (see above).
- The per-plugin `config` value is placed in the Rhai scope as `config`, but Rhai functions cannot read the caller's scope, so hooks cannot see it.
- The sample `.toml` files in `plugins/examples/` use a `[metadata]` table and fail to load. Several samples rely on uncalled hooks (`on_route`, `on_cost_calculate`, `on_budget_update`) or on the cache, metrics and HTTP functions listed above.

Known bugs in this area are tracked in [#18](https://github.com/goodput-dev/ultrallm/issues/18).
