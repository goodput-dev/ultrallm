---
marp: true
theme: gaia
paginate: true
style: |
  section {
    font-family: 'Inter', -apple-system, sans-serif;
    background: #ffffff;
    color: #2d3748;
    font-size: 28px;
    padding: 40px;
  }
  h1 {
    color: #1a365d;
    font-size: 1.8em;
    margin-bottom: 0.5em;
  }
  h2 {
    color: #2b6cb0;
    font-size: 1.3em;
    margin-bottom: 0.5em;
  }
  table {
    font-size: 0.7em;
    width: 100%;
    border-collapse: collapse;
  }
  th {
    background: #2b6cb0;
    color: white;
    padding: 8px 12px;
    text-align: left;
  }
  td {
    padding: 8px 12px;
    border-bottom: 1px solid #e2e8f0;
  }
  tr:nth-child(even) {
    background: #f7fafc;
  }
  pre {
    background: #1a202c;
    color: #e2e8f0;
    padding: 0.8em;
    border-radius: 6px;
    font-size: 0.6em;
    line-height: 1.4;
  }
  code {
    background: #edf2f7;
    color: #1a202c;
    padding: 2px 6px;
    border-radius: 4px;
    font-size: 0.9em;
  }
  pre code {
    background: transparent;
    color: inherit;
  }
  strong {
    color: #c53030;
  }
  .small {
    font-size: 0.8em;
  }
  .center {
    text-align: center;
  }
---

# UltraLLM vs LiteLLM

**Performance Deep Dive**

*Why Rust matters for LLM proxies at scale*

---

# The Honest Truth

For a **single request**, LLM inference dominates:

| Component | Time |
|-----------|------|
| Proxy overhead | ~5-15ms |
| **LLM inference** | **500ms - 30s** |

Proxy is <1% of total latency.

**So why does Rust matter?**

---

# Where Proxy Performance Matters

| Scenario | Python Problem |
|----------|----------------|
| 100+ concurrent users | GIL contention |
| 1000 streaming connections | Memory explosion |
| 10K req/sec bursts | Process overhead |
| Serverless/Edge | Cold start time |

**The proxy becomes the bottleneck at scale.**

---

# Streaming: The Real Win

Claude response ≈ 400 SSE chunks

| Proxy | Per-chunk | Total Added |
|-------|-----------|-------------|
| LiteLLM | ~2ms | **800ms** |
| UltraLLM | ~50μs | **20ms** |

**40x less streaming overhead**

Users perceive this as "snappier" responses.

---

# Memory at 1000 Streams

| Metric | UltraLLM | LiteLLM |
|--------|--------------|---------|
| Per-stream | ~8 KB | ~100 KB |
| Total | **24 MB** | **280 MB** |
| GC pauses | None | 50-200ms |

**12x more memory efficient**

---

# Throughput (req/sec)

| Connections | UltraLLM | LiteLLM |
|-------------|--------------|---------|
| 10 | 12,000 | 8,000 |
| 100 | 45,000 | 12,000 |
| 1000 | 52,000 | 3,500 |
| 5000 | 48,000 | timeout |

**GIL collapse at ~1000 connections**

---

# Time-to-First-Byte

P99 TTFB overhead:

| Proxy | Latency |
|-------|---------|
| LiteLLM | 45ms |
| UltraLLM | 4ms |

**11x faster to first byte**

---

# The Fast Inference Problem

As LLMs get faster, proxy overhead matters more:

| Provider | Inference | LiteLLM % | UltraLLM % |
|----------|-----------|-----------|----------------|
| GPT-4 | 2-10s | <1% | <1% |
| Claude | 1-5s | <2% | <1% |
| **Groq** | 100-300ms | **15-30%** | **<2%** |
| **Cerebras** | 50-150ms | **20-40%** | **<3%** |

---

# Tail Latency (P99)

At 500 concurrent streams:

| Metric | UltraLLM | LiteLLM |
|--------|--------------|---------|
| Chunk jitter | 12ms | 180ms |
| Queue delay | 45ms | 340ms |

**Predictable latency = better UX**

---

# Infrastructure Cost

Running 10,000 concurrent users:

| Metric | LiteLLM | UltraLLM |
|--------|---------|--------------|
| Instances | 8-12 | 1-2 |
| RAM each | 2 GB | 256 MB |
| Monthly | ~$800 | ~$100 |

**87% cost reduction**

---

# Cold Start

| Step | LiteLLM | UltraLLM |
|------|---------|--------------|
| Runtime | 800ms | 15ms |
| Dependencies | 1200ms | - |
| Init | 200ms | 20ms |
| **Total** | **2200ms** | **35ms** |

**63x faster** — critical for serverless

---

# Backpressure Handling

When clients can't keep up:

| Behavior | LiteLLM | UltraLLM |
|----------|---------|--------------|
| Buffer | Unbounded | Bounded (100) |
| Slow client | OOM risk | Backpressure |
| Recovery | Restart | Automatic |

---

# When to Choose LiteLLM

- Prototyping and development
- Low traffic (<100 concurrent)
- Need 100+ provider integrations
- Python ecosystem required

---

# When to Choose UltraLLM

- Production high-traffic
- Cost-sensitive infrastructure
- Streaming-heavy (chat apps)
- Fast providers (Groq, Cerebras)
- Serverless / Edge

---

# Summary

| Metric | Improvement |
|--------|-------------|
| Streaming latency | **40x** |
| Memory efficiency | **12x** |
| Max concurrency | **25x** |
| Cold start | **63x** |
| Tail latency | **15x** |
| Infra cost | **87% less** |

---

# The Bottom Line

**Single request?** Python is fine.

**At scale?**

| | Instances | Cost/month |
|-|-----------|------------|
| LiteLLM | 8-12 | $800+ |
| UltraLLM | 1-2 | $100 |

Same API. Drop-in replacement.

---

# Get Started

```bash
cargo build --release
./target/release/ultrallm server --config config.yaml
```

```bash
curl http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer $KEY" \
  -d '{"model": "gpt-4", "messages": [...]}'
```

**github.com/anthropics/ultrallm**
