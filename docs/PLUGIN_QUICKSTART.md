# Plugin Quick Start

Plugins are [Rhai](https://rhai.rs/) scripts loaded at startup (the `plugins` Cargo feature, part of the default `full` build). Today they run only on `/v1/chat/completions` and are mostly observers. Read the limits in [PLUGIN_SYSTEM.md](PLUGIN_SYSTEM.md#current-limits) before building on them.

## 1. Write the script

`plugins/hello.rhai`:

```rhai
fn on_request(ctx) {
    log_info(`request for model ${ctx.request.model}`);
}
```

A hook that returns nothing lets the request continue.

## 2. Declare it

Each plugin needs metadata that lists its hooks. A plugin without metadata loads but has no hooks, so it never runs. The simplest way to give it metadata is an explicit entry in the server config:

```yaml
plugins:
  enabled: true
  plugins:
    - path: ./plugins/hello.rhai     # relative to the server's working directory
      name: hello
      version: "1.0.0"
      hooks: [on_request]
      priority: 0
      enabled: true
```

`path`, `name`, `version`, `hooks`, `priority` and `enabled` are all required. Alternatively, set `directory: ./plugins` and put a flat `plugins/hello.toml` next to the script:

```toml
path = "plugins/hello.rhai"
name = "hello"
version = "1.0.0"
hooks = ["on_request"]
priority = 0
enabled = true
```

## 3. Run

```bash
RUST_LOG=info ./target/release/ultrallm server --config config.yaml
```

Startup logs `Loaded 1 plugin(s)`. Send a chat completion and look for `request for model ...` under the `plugin` log target.

## Rejecting a request

Returning a string aborts. Any `ABORT:` prefix is stripped, and the client gets HTTP 400 with error code `plugin_abort`:

```rhai
fn on_request(ctx) {
    if ctx.request.model == "forbidden-model" {
        return "ABORT:model not allowed";
    }
}
```

This works only for **streaming** chat completions (`"stream": true`). On the non-streaming path every hook's return value is discarded, so a plugin cannot block or change those requests.

## Next

- [PLUGIN_SYSTEM.md](PLUGIN_SYSTEM.md): hooks, context fields, functions and limits.
- [../plugins/examples/](../plugins/examples/): sample scripts. Many use hooks that are never called or API functions that do not work yet (see the reference), and their `.toml` files use a `[metadata]` table that the loader rejects.

Known bugs in this area are tracked in [#18](https://github.com/goodput-dev/ultrallm/issues/18).
