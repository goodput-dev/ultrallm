# Supply-Chain Provenance

*MIT core.*

The release workflows sign every artifact with cosign (keyless, recorded in the Rekor transparency log), publish a CycloneDX SBOM, and attach a SLSA build-provenance attestation. With these you can check that a binary or image was built by this repository's CI and has not been altered since.

**No tagged release or container image has been published yet.** Everything below describes what `.github/workflows/release.yml` and `docker.yml` produce when a `v*` tag is pushed. The verification commands apply once releases exist. Until then, build from source.

## What a release contains

`release.yml` builds `x86_64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin` and `aarch64-apple-darwin` with the default features (no `enterprise`, no `fips`), then publishes:

| Artifact | Purpose |
|---|---|
| `ultrallm-<tag>-<target>.tar.gz` | the binary |
| `SHA256SUMS.txt` | checksums of the tarballs |
| `ultrallm-<tag>.cdx.json` | one CycloneDX SBOM for the source tree (Syft, via `anchore/sbom-action`) |
| `<file>.sig` + `<file>.pem` | cosign keyless signature and certificate for each tarball, `SHA256SUMS.txt` and the SBOM |
| SLSA attestation | build provenance for the tarballs (`actions/attest-build-provenance`), stored in GitHub's attestation store |

`docker.yml` builds `ghcr.io/goodput-dev/ultrallm` from the default `Dockerfile` for `linux/amd64` and `linux/arm64`, with BuildKit provenance (`mode=max`) and SBOM attestations. It then signs the image digest with cosign and pushes a SLSA attestation to the registry. `Dockerfile.distroless` is not built or published by CI.

## Verify a binary (once releases exist)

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
