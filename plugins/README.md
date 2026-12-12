# UltraLLM Plugins

This directory contains Rhai-based plugins for extending UltraLLM proxy functionality.

## Quick Start

1. Place your `.rhai` plugin files in this directory
2. Optionally create a matching `.toml` metadata file
3. Enable plugins in your `config.yaml`:

```yaml
plugins:
  enabled: true
  directory: "./plugins"
```

4. Restart the server - plugins will be auto-loaded!

## Example Plugins

The `examples/` directory contains reference implementations:

### request_logger.rhai
Comprehensive logging of requests and responses with cost tracking.

**Hooks**: `on_request`, `on_response`

### model_router.rhai
Custom routing logic for VIP users and time-based model selection.

**Hooks**: `on_route`, `on_response`
**Features**:
- VIP user upgrades (gpt-3.5 → gpt-4)
- Off-peak hour downgrading for cost savings
- Metadata tracking for routing decisions

### content_filter.rhai
Content moderation and safety filtering.

**Hooks**: `on_request`, `on_error`
**Features**:
- Prohibited term blocking
- Message length limits
- Regex-based content scanning

### cost_optimizer.rhai
Dynamic pricing and budget management.

**Hooks**: `on_cost_calculate`, `on_budget_check`
**Features**:
- Volume discounts (10% for 10K+ tokens)
- VIP discounts (15% additional)
- Extended budget limits for premium users

## Plugin Structure

### Minimal Plugin

```rhai
// my_plugin.rhai
fn on_request(context) {
    log_info("Request received");
    context  // Return context to continue
}
```

### With Metadata

```toml
# my_plugin.toml
[metadata]
name = "my_plugin"
version = "1.0.0"
hooks = ["on_request"]
priority = 0
enabled = true
```

## Available Hooks

- `on_request` - Modify incoming requests
- `on_auth` - Custom authentication
- `on_route` - Influence routing decisions
- `on_cache_check` - Modify cache lookups
- `on_cache_hit` - Validate cached responses
- `on_budget_check` - Adjust budget limits
- `on_provider_request` - Last chance request modification
- `on_provider_response` - Transform provider responses
- `on_cost_calculate` - Modify cost calculations
- `on_cache_store` - Control caching behavior
- `on_budget_update` - Adjust cost recording
- `on_log` - Add logging metadata
- `on_webhook` - Modify webhook payloads
- `on_response` - Final response modification
- `on_error` - Error handling and recovery
- `on_complete` - Cleanup and analytics

## Plugin API

### Logging
```rhai
log_info("message");
log_warn("message");
log_error("message");
log_debug("message");
```

### Utilities
```rhai
let id = uuid();
let timestamp = now();
let hash = hash("text");
```

### String Operations
```rhai
if starts_with(text, "prefix") { }
if ends_with(text, "suffix") { }
let lower = to_lowercase(text);
let parts = split(text, ",");
```

### JSON
```rhai
let obj = json_parse('{"key":"value"}');
let str = json_stringify(obj);
```

### Regex
```rhai
if regex_match(r"\d+", text) { }
let cleaned = regex_replace(r"[^a-z]", text, "");
```

See [PLUGIN_SYSTEM.md](../docs/PLUGIN_SYSTEM.md) for complete documentation.

## Development Workflow

1. **Create**: Write plugin in `.rhai` file
2. **Metadata**: Add `.toml` with plugin info
3. **Test**: Reload plugin via API or restart server
4. **Monitor**: Check logs for execution
5. **Iterate**: Modify and reload

## Best Practices

✅ **DO**:
- Validate all inputs before use
- Use `log_debug` for development
- Return `context` to continue processing
- Use `metadata` for plugin communication
- Test with various request types

❌ **DON'T**:
- Assume data always exists
- Log sensitive information
- Create infinite loops
- Exceed resource limits
- Modify read-only context fields

## Security

Plugins run in a secure sandbox with:
- No file system access
- No network access
- Limited memory and operations
- No unsafe code execution

## Troubleshooting

**Plugin not loading?**
- Check syntax errors in logs
- Verify `.toml` format is valid
- Ensure hooks are declared in metadata

**Plugin not executing?**
- Verify `enabled: true` in metadata
- Check hook name spelling
- Confirm priority ordering

**Need help?**
- Read the [Plugin System Documentation](../docs/PLUGIN_SYSTEM.md)
- Check [example plugins](examples/)
- Review server logs for errors

## Contributing

Share your plugins with the community!

1. Test thoroughly
2. Add comments and documentation
3. Include example usage
4. Submit a pull request

Happy plugin development! 🚀
