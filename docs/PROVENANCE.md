# Supply-Chain Provenance

*MIT core.*

The release workflows sign every artifact with cosign (keyless, recorded in the Rekor transparency log), publish a CycloneDX SBOM, and attach a SLSA build-provenance attestation. With these you can check that a binary or image was built by this repository's CI and has not been altered since.

Releases start at [v0.1.0](https://github.com/goodput-dev/ultrallm/releases/tag/v0.1.0). Everything below is what `.github/workflows/release.yml` and `docker.yml` produce when a `v*` tag is pushed.

## What a release contains

`release.yml` builds each target on a native runner (no `enterprise`, no `fips`):

| Target | Features |
|---|---|
| `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | default (`full`); links `libxmlsec1` dynamically |
| `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` | `full` minus `sso-saml` and `local-embeddings`, plus `vendored-openssl`; fully static |
| `aarch64-apple-darwin` | `full` minus `sso-saml` |
| `x86_64-apple-darwin` | `full` minus `sso-saml` and `local-embeddings` |

`sso-saml` only adds the `samael` crate (and with it `libxmlsec1`); the SAML handler itself is part of every server build. It then publishes:

| Artifact | Purpose |
|---|---|
| `ultrallm-<tag>-<target>.tar.gz` | the binary, `LICENSE` and `README.md` |
| `ultrallm-<tag>-<target>.tar.gz.sha256` | checksum of one tarball (what `install.sh` checks) |
| `SHA256SUMS.txt` | checksums of all tarballs |
| `install.sh` | the installer, as on `main` at release time |
| `ultrallm-<tag>.cdx.json` | one CycloneDX SBOM for the source tree (Syft, via `anchore/sbom-action`) |
| `<file>.sig` + `<file>.pem` | cosign keyless signature and certificate for each tarball, `SHA256SUMS.txt` and the SBOM |
| SLSA attestation | build provenance for the tarballs (`actions/attest-build-provenance`), stored in GitHub's attestation store |

`docker.yml` builds `ghcr.io/goodput-dev/ultrallm` from the default `Dockerfile` on native `linux/amd64` and `linux/arm64` runners, pushes both by digest and merges them into one multi-arch tag (`<version>`, `<major>.<minor>`, `v<version>` and, for non-prerelease tags, `latest`). It then signs the manifest digest with cosign and pushes a SLSA attestation to the registry. `Dockerfile.distroless` is not built or published by CI.

## Verify a binary

```bash
ultrallm verify        # prints build version, arch, edition and these commands

sha256sum --check --ignore-missing SHA256SUMS.txt

cosign verify-blob \
  --certificate ultrallm-<tag>-<target>.tar.gz.pem \
  --signature   ultrallm-<tag>-<target>.tar.gz.sig \
  --certificate-identity-regexp '^https://github.com/goodput-dev/ultrallm/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  ultrallm-<tag>-<target>.tar.gz

gh attestation verify ultrallm-<tag>-<target>.tar.gz --repo goodput-dev/ultrallm
```

`ultrallm verify` only prints guidance. It does not check anything itself.

## Verify an image (once images exist)

```bash
cosign verify ghcr.io/goodput-dev/ultrallm@<digest> \
  --certificate-identity-regexp '^https://github.com/goodput-dev/ultrallm/.github/workflows/docker.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify oci://ghcr.io/goodput-dev/ultrallm@<digest> --repo goodput-dev/ultrallm
```

## SLSA level

The workflows are designed for **SLSA Build Level 2**: they build on a hosted service (GitHub Actions) and produce signed provenance. Reaching L3 needs an isolated builder, such as the SLSA GitHub generator reusable workflow, and commit-SHA pins for every third-party action. Today most actions are pinned by tag (`ossf/scorecard-action` is SHA-pinned, `aquasecurity/trivy-action` floats on `@master`). See [COMPLIANCE_OSSF.md](COMPLIANCE_OSSF.md).

## CI

Provenance steps request only the permissions they need (`id-token: write`, `attestations: write`). Supply-chain posture is also checked by [OpenSSF Scorecard](../.github/workflows/scorecard.yml) and by `cargo-deny` in `ci.yml`, and the pushed image is scanned with Trivy.

Known bugs in this area are tracked in [#19](https://github.com/goodput-dev/ultrallm/issues/19).
