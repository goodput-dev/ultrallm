# FIPS-140-3 Mode

!!! info "Enterprise build"
    Available in the enterprise + `fips` build. This page summarizes the canonical reference at `docs/FIPS.md`.

UltraLLM can be built against the **aws-lc-rs FIPS-140-3 validated cryptographic module** and will install it as the process-wide rustls crypto provider at startup. This is a hard gate for FedRAMP / DoD (IL4–5) deployments — and one a Python-stack proxy using `pynacl`/`scrypt` structurally cannot clear.

## Building

```bash
cargo build --release --features "full,enterprise,fips"
```

The `fips` feature enables `aws-lc-rs` with its `fips` feature, which builds the validated AWS-LC module. The build host needs the AWS-LC FIPS toolchain: **CMake, a C compiler, and Go** (and typically Clang). The provided `Dockerfile.distroless` can be built with `,fips` added to its feature list on a suitably-equipped builder.

## Running

```bash
ultrallm server --config prod.yaml --fips
# or: security.fips: true  in config; or ULTRALLM_FIPS=1
```

At startup a FIPS build logs:

```
FIPS mode active: aws-lc-rs FIPS-validated crypto provider installed
```

`--fips` **fails closed**: if the binary was *not* built with the `fips` feature, startup aborts with an error rather than silently running non-validated crypto.

## What's in the boundary today

- **In boundary:** the rustls TLS stack and any crypto routed through the installed aws-lc-rs provider use the FIPS-validated module.
- **Honest scope:** application-layer hashing that currently uses the pure-Rust `sha2`/`hmac` crates, and the `bcrypt` password hash (not a FIPS-approved KDF), are **not yet** routed through the validated module. Migrating these call sites to aws-lc-rs (and `bcrypt` → PBKDF2) is the documented follow-up to complete a full validated boundary.

!!! warning "Accreditation boundary"
    UltraLLM does not claim to itself hold a FIPS certificate; it uses the aws-lc-rs validated module. State your accreditation boundary accordingly.

See `docs/FIPS.md` for the full reference.
