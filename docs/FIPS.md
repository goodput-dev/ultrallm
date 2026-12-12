# FIPS 140-3 Mode

*The `fips` Cargo feature implies `enterprise`, so a FIPS build includes the BSL-1.1 components (see [../LICENSING.md](../LICENSING.md)). No license token is required for FIPS mode.*

A `fips` build links the **aws-lc-rs FIPS 140-3 validated module** (AWS-LC) and installs aws-lc-rs as the process-wide default rustls crypto provider at startup.

## Building

```bash
cargo build --release --features "full,enterprise,fips"
```

The `fips` feature enables `aws-lc-rs` with its own `fips` feature, which builds the validated AWS-LC module from source. The build host needs **CMake, a C compiler and Go**, and usually Clang. Non-default feature sets currently fail to compile ([#8](https://github.com/goodput-dev/ultrallm/issues/8)). `--all-features` (the set CI builds) is equivalent to the command above. `Dockerfile.distroless` does not include `fips`, and its builder image lacks CMake and Go, so adding `fips` there also needs a different builder. No published release is built with `fips`.

## Running

```bash
ultrallm server --config prod.yaml --fips
# or security.fips: true in the config, or ULTRALLM_FIPS=1
```

`--fips` **fails closed**: if the binary was not built with the `fips` feature, startup aborts with an error instead of running with non-validated crypto. Without `--fips`, a `fips` build still installs the provider.

Every command in a `fips` build, `--fips` or not, logs this at startup:

```
FIPS mode active: aws-lc-rs FIPS-validated crypto provider installed
```

`ultrallm verify` also prints `fips: enabled` for such a build.

## What is inside the validated boundary

- **Inside:** TLS handled by rustls through the default provider, which covers the server's own TLS listener (`axum-server`) and rustls-based clients that use the process default.
- **Outside:**
  - The outbound HTTP client (`reqwest`) is built with default features. On Linux those use native-tls (system OpenSSL), not rustls, so connections to LLM providers are not covered.
  - The provider installed is `rustls::crypto::aws_lc_rs::default_provider()`, not a FIPS-restricted provider, so it can still negotiate suites that are not FIPS-approved, such as ChaCha20-Poly1305 and X25519.
  - Application-level hashing and HMAC use the pure-Rust `sha2`/`hmac` crates. Audit and license signatures use `ed25519-dalek`. Passwords are hashed with `bcrypt`, which is not a FIPS-approved KDF.

UltraLLM does not hold a FIPS certificate. It links a module that does. Define your accreditation boundary with the gaps above in mind.

Known bugs in this area are tracked in [#19](https://github.com/goodput-dev/ultrallm/issues/19).
